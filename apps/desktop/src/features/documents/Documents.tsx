import { instructionModeCopy } from "@/features/instructions/mode-copy";
import { emptyCopy } from "@/lib/empty-copy";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { Count } from "@/components/ui/count";
import { NavigatorSearch } from "@/components/ui/navigator";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import {
  useGroupFolds,
  useGroupedListFocus,
} from "@/components/ui/use-grouped-list";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { DocumentRowMenu } from "./DocumentRowMenu";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { setPreference, usePreferences } from "@/lib/preferences";
import { Pager } from "@/components/ui/pager";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { StatusDot } from "@/components/ui/status-dot";
import { documentRowContext, groupRowContext } from "./row-context";
import { highlight, matchesTitle } from "./search-match";
import { Item } from "@/components/ui/item";
import { formatCount, formatDateTime, listTime } from "@/lib/format";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import {
  LibraryTagDisplayOptions,
  LibraryTagFilterChips,
  LibraryTagFilterMenu,
} from "@/features/tags/LibraryTagControls";
import {
  groupLibraryRows,
  tagOccurrence,
} from "@/features/tags/library-tag-sections";
import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import {
  handleLibraryRowTagNavigation,
  isLibraryRowTagEscape,
  useLibraryTagDisplay,
} from "@/features/tags/library-tags";
import { LibraryRowTags } from "@/features/tags/LibraryRowTags";
import { ContextGraphNavigation } from "./navigation";
import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Skeleton } from "@/components/ui/skeleton";
import { Button } from "@/components/ui/button";
import { enter } from "@/components/ui/enter";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { WaitingGate } from "@/components/ui/waiting";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { documents, type Document, type DocumentSummary } from "./api";
import { DocumentEditor, type DocumentReading } from "./DocumentEditor";
import { skip, updateRead, useRead, useWrote } from "@/lib/workspace-reads";
import { useWaiting, useWaitingDelay } from "@/lib/waiting";
import {
  useDocumentAll,
  useDocumentPins,
  useDocumentRecent,
  useDocumentSearch,
  useDocumentSearchHidden,
  useDocumentTrash,
  useDocumentWork,
  useDocumentWorkGroup,
} from "./document-reads";
import { documentRowRead } from "./document-row-read";
import { toFailure } from "@/lib/api/bridge-failure";
import type { PlaceStore } from "@/app/navigation";
import { DOCUMENTS_PLACE_KEY } from "./documents-place";
import { WorkflowGuideReader } from "@/features/instructions/WorkflowGuideDocument";

/** A one-line thought is its own heading and snippet; show it once. */
function sameText(a: string, b: string) {
  const norm = (text: string) =>
    text.replace(/\s+/g, " ").replace(/…$/, "").trim().toLowerCase();
  return norm(a) === norm(b);
}
export type DocumentCommands = {
  search: () => void;
  pin: (() => void) | null;
  pinned: boolean;
};

const EMPTY_DOCUMENTS: DocumentSummary[] = [];
/** Gray rows in the real row height, while a list loads. */
function ListLoading({ label }: { label: string }) {
  return (
    <div className="documents-loading" role="status">
      <span className="sr-only">{label}</span>
      <div className="documents-loading-row">
        <Skeleton immediate className="h-3 w-[64%]" />
        <Skeleton immediate className="h-2.5 w-[38%]" />
      </div>
      <div className="documents-loading-row">
        <Skeleton immediate className="h-3 w-[48%]" />
        <Skeleton immediate className="h-2.5 w-[46%]" />
      </div>
      <div className="documents-loading-row">
        <Skeleton immediate className="h-3 w-[72%]" />
        <Skeleton immediate className="h-2.5 w-[30%]" />
      </div>
      <div className="documents-loading-row">
        <Skeleton immediate className="h-3 w-[55%]" />
        <Skeleton immediate className="h-2.5 w-[38%]" />
      </div>
      <div className="documents-loading-row">
        <Skeleton immediate className="h-3 w-[40%]" />
        <Skeleton immediate className="h-2.5 w-[46%]" />
      </div>
      <div className="documents-loading-row">
        <Skeleton immediate className="h-3 w-[61%]" />
        <Skeleton immediate className="h-2.5 w-[30%]" />
      </div>
    </div>
  );
}

/** How many rows of a group or a result part are drawn before "Show N more". */
const FIRST_ROWS = 8;

export function Documents({
  capture,
  active,
  onCapture,
  onCaptureClose,
  currentTicket,
  onOpenTicket,
  onOpenPlan,
  target,
  onDocumentClose,
  listRequest,
  backLabel = "Back to Documents",
  preferReturnCrumb = false,
  onCommandsChange,
  places,
  onOpened,
  onDropped,
}: {
  /** A Document is now open in the reader, however it was reached. */
  onOpened?: (id: string) => void;
  /** The remembered Document no longer existed on return and was closed. */
  onDropped?: () => void;
  /** Where the open Document and its scroll are kept while Documents is away. */
  places?: PlaceStore;
  onCommandsChange?: (commands: DocumentCommands | null) => void;
  /** Names where the reader's Back button goes: the list, or the ticket it was opened from. */
  backLabel?: string;
  preferReturnCrumb?: boolean;
  capture: boolean;
  active: boolean;
  onCapture?: () => void;
  onCaptureClose: () => void;
  currentTicket: string | null;
  onOpenTicket: (reference: string) => void;
  onOpenPlan: (id: string) => void;
  target: { id: string | null; key: number; recall?: boolean } | null;
  onDocumentClose?: () => void;
  /** Changes when the sidebar asks for the list while a reader is open. */
  listRequest?: number;
}) {
  const openGraph = useContext(ContextGraphNavigation);
  // The button a step used, so the Document it opens takes focus on the same one.
  const steppedWith = useRef<"previous" | "next" | null>(null);
  const [readerCloseRequest, setReaderCloseRequest] = useState(0);
  const page = useRef<HTMLDivElement>(null);
  const navigator = useRef<HTMLDivElement>(null);
  const listBody = useRef<HTMLDivElement>(null);
  const searchTrigger = useRef<HTMLButtonElement>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const restoreSearchFocus = useRef(false);
  useEffect(() => {
    if (!searchOpen && restoreSearchFocus.current) {
      restoreSearchFocus.current = false;
      searchTrigger.current?.focus();
    }
  }, [searchOpen]);
  const [hovered, setHovered] = useState(false);
  const [listFocused, setListFocused] = useState(false);
  const tagDisplay = useLibraryTagDisplay("documents", active);
  // What Documents opens on, and the order of Recent, are kept on this computer.
  const {
    documentsView: view,
    documentsSort: sort,
    openDocuments,
  } = usePreferences();
  const expanded = openDocuments === "expanded";
  const [showTrash, setShowTrash] = useState(false);
  const sorted = view === "recent" && sort !== "opened";
  // Plan groups, Open tickets and Instructions start open. The two folds of old work start closed.
  const { isOpen: groupOpen, setOpen: setGroupOpen } =
    useGroupFolds("documentGroups");
  const finishedOpen = groupOpen("finished", false);
  const unlinkedOpen = groupOpen("unlinked", false);
  const [selected, setSelected] = useState<Document | null>(null);
  // Documents stays mounted while hidden, but a hidden reader loses its scroll.
  // The place says which Document is open and how far it is scrolled.
  const openNow = useRef(selected);
  const followedLink = useRef<HTMLElement | null>(null);
  openNow.current = selected;
  useLayoutEffect(() => {
    if (!active) return;
    const link = followedLink.current;
    followedLink.current = null;
    const open = openNow.current;
    const place = places?.recall("documents", DOCUMENTS_PLACE_KEY);
    if (!open) {
      if (place?.open) places?.forget("documents", DOCUMENTS_PLACE_KEY);
      return;
    }
    if (place?.open === open.id) {
      const reader = page.current?.querySelector(".document-main");
      if (reader) reader.scrollTop = place.scroll;
    } else {
      places?.remember("documents", DOCUMENTS_PLACE_KEY, {
        open: open.id,
        title: open.title,
        scroll: 0,
      });
    }
    if (link && page.current?.contains(link))
      link.focus({ preventScroll: true });
  }, [active, selected?.id, places]);
  // A Document that no longer exists when Documents is shown again closes
  // without a word.
  const activation = useRef(0);
  const onDroppedNow = useRef(onDropped);
  useEffect(() => {
    onDroppedNow.current = onDropped;
  });
  useEffect(() => {
    const open = openNow.current;
    const check = ++activation.current;
    if (!active || !open) return;
    void documents.version(open.id).catch((reason: unknown) => {
      if (toFailure(reason).code !== "not_found") return;
      // An answer for an earlier activation, or for a Document no longer open,
      // is not about what is open now: it must not close it or forget its place.
      if (check !== activation.current || openNow.current?.id !== open.id)
        return;
      setSelected((now) => (now?.id === open.id ? null : now));
      places?.forget("documents", DOCUMENTS_PLACE_KEY);
      onDroppedNow.current?.();
    });
  }, [active, places]);
  const readerRow = useRead(documentRowRead, selected?.id ?? skip, { active });
  const readerPinned = readerRow.value?.pinned ?? false;
  const readerArchivedInstruction =
    readerRow.value?.instruction_project?.archived === true ||
    (Boolean(selected?.project_id) && !readerRow.value);
  const canToggleReaderPin =
    readerRow.value?.pinned !== undefined && !readerArchivedInstruction;
  const wrote = useWrote();
  const Reader =
    selected?.role?.kind === "workflow_guide"
      ? WorkflowGuideReader
      : DocumentEditor;
  // Documents opened since the list was read: their rows lose the unread dot at once.
  const [openedHere, setOpenedHere] = useState<ReadonlySet<string>>(new Set());
  // Reader identity and failure outlive unrelated successful navigator reads.
  const [opening, setOpening] = useState<{
    id: string;
    failure: FailureDescription | null;
  } | null>(null);
  const slowOpening = useWaitingDelay(
    opening !== null && !opening.failure,
    opening?.id ?? null,
  );
  const openGeneration = useRef(0);
  const onOpenedNow = useRef(onOpened);
  useEffect(() => {
    onOpenedNow.current = onOpened;
  });
  const loadReader = useCallback(
    (id: string, options?: { silentNotFound?: boolean }) => {
      const request = ++openGeneration.current;
      setOpening({ id, failure: null });
      setSelected(null);
      return documents.open(id).then(
        (doc) => {
          setOpenedHere((seen) => new Set(seen).add(id));
          if (request !== openGeneration.current) return false;
          setSelected(doc);
          setOpening(null);
          setReaderError(null);
          onOpenedNow.current?.(doc.id);
          return true;
        },
        (reason: unknown) => {
          if (request !== openGeneration.current) return false;
          if (
            options?.silentNotFound &&
            toFailure(reason).code === "not_found"
          ) {
            setOpening(null);
            setSelected(null);
            places?.forget("documents", DOCUMENTS_PLACE_KEY);
            onDroppedNow.current?.();
            return false;
          }
          setOpening({
            id,
            failure: describeFailure(reason, "open the Document"),
          });
          return false;
        },
      );
    },
    [places],
  );
  useEffect(() => {
    if (!active || (!selected && !opening)) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !matchesShortcut(event, "close")) return;
      if (
        document.querySelector(
          '[role="dialog"], [role="menu"], [role="listbox"]',
        )
      )
        return;
      if (
        event.target instanceof HTMLElement &&
        event.target.closest("input, textarea, [contenteditable]")
      )
        return;
      if (page.current?.querySelector('[aria-label="Edit controls"]')) return;
      event.preventDefault();
      if (opening) {
        openGeneration.current++;
        setOpening(null);
        onDocumentClose?.();
      } else setReaderCloseRequest((value) => value + 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, selected, opening, onDocumentClose]);
  const [includeSupport, setIncludeSupport] = useState(false);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<LibraryTagFilter>();
  const [groupedByTag, setGroupedByTag] = useState(false);
  const searching = query.trim() !== "";
  // Action failures (restore, pin, menu mutations) stay independent of each list's read failure.
  const [actionError, setActionError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  // The reader's failure (pin, keep, tags), shown in the reader only.
  const [readerError, setReaderError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [keptId, setKeptId] = useState<string | null>(null);
  // The Document last restored from Trash, said where the Include toggle sits
  // outside Trash, so nothing moves.
  const [restored, setRestored] = useState<DocumentSummary | null>(null);
  // The Trash row whose Restore takes focus once the list reloads.
  const focusAfterRestore = useRef<{
    index: number;
    before: DocumentSummary[] | undefined;
    origin: Element | null;
  } | null>(null);
  const focusAfterClose = useRef<string | null>(null);
  const trashList = useRef<HTMLElement>(null);
  const restoredOpen = useRef<HTMLButtonElement>(null);

  const holdLiveChanges = active && (hovered || listFocused);
  const browsing = active && !showTrash && !searching;
  const workRead = useDocumentWork(
    includeSupport,
    filter,
    browsing,
    holdLiveChanges,
  );
  const pinsRead = useDocumentPins(filter, browsing, holdLiveChanges);
  const recentRead = useDocumentRecent(
    includeSupport,
    filter,
    browsing && view === "recent" && !sorted,
    holdLiveChanges,
  );
  const allRead = useDocumentAll(
    sort === "title" ? "title" : "updated",
    includeSupport,
    filter,
    browsing && sorted,
    holdLiveChanges,
  );
  const trashRead = useDocumentTrash(
    filter,
    active && showTrash,
    holdLiveChanges,
  );
  const searchRead = useDocumentSearch(
    searching ? { query, includeSupport, tagFilter: filter } : skip,
    active && searching,
    holdLiveChanges,
  );

  const workWait = useWaiting(workRead, {
    isEmpty: (w) =>
      w.groups.length === 0 &&
      (w.instructions?.length ?? 0) === 0 &&
      w.finished === 0 &&
      w.unlinked === 0,
    resetKey: filter,
  });
  const pinsWait = useWaiting(pinsRead, { resetKey: filter });
  const recentWait = useWaiting(recentRead, { resetKey: filter });
  const allWait = useWaiting(allRead, {
    resetKey: `${sort}:${JSON.stringify(filter)}`,
  });
  const trashWait = useWaiting(trashRead, { resetKey: filter });
  const hasKeptSearchResults = (searchRead.value?.length ?? 0) > 0;
  const searchWait = useWaiting(searchRead, {
    isEmpty: (rows) => rows.length === 0,
    keepPreviousPastDelay: hasKeptSearchResults,
    resetKey: JSON.stringify([query, filter, includeSupport]),
  });

  const [answeredQuery, setAnsweredQuery] = useState("");
  if (searching && searchRead.current && answeredQuery !== query) {
    setAnsweredQuery(query);
  } else if (!searching && answeredQuery !== "") {
    setAnsweredQuery("");
  }
  const markQuery = searching
    ? searchRead.current
      ? query
      : answeredQuery
    : query;

  const work = workRead.value ?? null;
  const pins = pinsRead.value ?? EMPTY_DOCUMENTS;
  const pinsLoaded = pinsRead.value !== undefined;
  // Own pin toggles rewrite `pinsRead` immediately so the row's Pin button
  // reflects its new state right away, while Pinned/Recent section grouping
  // stays put until focus and pointer leave the list body.
  const [pinGroupState, setPinGroupState] = useState<{
    filter: LibraryTagFilter | undefined;
    browsing: boolean;
    loaded: boolean;
    pins: DocumentSummary[];
    syncNow: boolean;
  }>({
    filter,
    browsing,
    loaded: pinsLoaded,
    pins,
    syncNow: false,
  });
  if (
    pinGroupState.filter !== filter ||
    pinGroupState.browsing !== browsing ||
    (!pinGroupState.loaded && pinsLoaded) ||
    !holdLiveChanges
  ) {
    if (
      pinGroupState.filter !== filter ||
      pinGroupState.browsing !== browsing ||
      pinGroupState.loaded !== pinsLoaded ||
      pinGroupState.pins !== pins ||
      pinGroupState.syncNow
    ) {
      setPinGroupState({
        filter,
        browsing,
        loaded: pinsLoaded,
        pins,
        syncNow: false,
      });
    }
  } else if (pinGroupState.syncNow && pinGroupState.pins !== pins) {
    setPinGroupState({
      filter,
      browsing,
      loaded: pinsLoaded,
      pins,
      syncNow: false,
    });
  } else if (
    pinGroupState.syncNow &&
    !pinsRead.loadingMore &&
    pinsRead.failedMore
  ) {
    setPinGroupState({ ...pinGroupState, syncNow: false });
  }
  const groupPins = pinGroupState.pins;
  const showMorePins = () => {
    setPinGroupState((prev) => ({ ...prev, syncNow: true }));
    void pinsRead.showMore();
  };
  const retryPins = () => {
    setPinGroupState((prev) => ({ ...prev, syncNow: true }));
    void pinsWait.retry().finally(() => {
      setPinGroupState((prev) =>
        prev.syncNow ? { ...prev, syncNow: false } : prev,
      );
    });
  };
  const recent = recentRead.value ?? [];
  const all = allRead.value ?? [];
  const trash = trashRead.value ?? [];
  const results = searchRead.value ?? [];
  const currentGuideId = work
    ? (work.instructions?.find((doc) => doc.active_workflow_guide)?.id ?? null)
    : undefined;

  const trashSnapshotRef = useRef({
    filter,
    value: trashRead.value,
  });
  useLayoutEffect(() => {
    trashSnapshotRef.current = { filter, value: trashRead.value };
  }, [filter, trashRead.value]);

  const trashCurrent = trashRead.current;
  const trashValue = trashRead.value;
  useEffect(() => {
    const focus = focusAfterRestore.current;
    if (!active || !showTrash) {
      focusAfterRestore.current = null;
      return;
    }
    if (!focus || !trashCurrent || trashValue === focus.before) return;
    focusAfterRestore.current = null;
    // A deliberate focus move while the read was pending wins. Removing the
    // original row naturally sends focus to body and still needs recovery.
    if (
      document.activeElement !== focus.origin &&
      !(document.activeElement === document.body && !focus.origin?.isConnected)
    )
      return;
    const buttons = [
      ...(trashList.current?.querySelectorAll<HTMLButtonElement>(
        "[data-restore]",
      ) ?? []),
    ];
    (
      buttons[Math.min(focus.index, buttons.length - 1)] ?? restoredOpen.current
    )?.focus();
  }, [trashCurrent, trashValue, active, showTrash]);

  const foldOpen = active && view === "current" && !showTrash && !searching;
  const finished = useDocumentWorkGroup(
    { group: "finished", includeSupport, tagFilter: filter },
    foldOpen && (groupedByTag ? Boolean(work?.finished) : finishedOpen),
    holdLiveChanges,
    workRead.current && work ? work.finished : undefined,
  );
  const unlinked = useDocumentWorkGroup(
    { group: "unlinked", includeSupport, tagFilter: filter },
    foldOpen && (groupedByTag ? Boolean(work?.unlinked) : unlinkedOpen),
    holdLiveChanges,
    workRead.current && work ? work.unlinked : undefined,
  );

  const chooseFilter = (next: LibraryTagFilter | undefined) => {
    if (next === filter) return;
    focusAfterRestore.current = null;
    setFilter(next);
    setActionError(null);
  };
  const filterByTag = (name: string) => {
    const tag = tagDisplay.vocabulary?.tags.find((tag) => tag.name === name);
    const groupId = tag?.group_id;
    if (groupId && tag) {
      const selection = filter?.tag_groups?.find(
        ({ group_id }) => group_id === groupId,
      );
      if (selection?.tag_ids.includes(tag.id)) return;
      chooseFilter({
        ...filter,
        tag_groups: [
          ...(filter?.tag_groups?.filter(
            ({ group_id }) => group_id !== groupId,
          ) ?? []),
          {
            group_id: groupId,
            tag_ids: [...(selection?.tag_ids ?? []), tag.id],
            include_empty: selection?.include_empty ?? false,
          },
        ],
      });
    } else if (tag) {
      if (!filter?.tag_ids?.includes(tag.id))
        chooseFilter({
          ...filter,
          tag_ids: [...(filter?.tag_ids ?? []), tag.id],
        });
    } else if (!filter?.tags?.includes(name)) {
      chooseFilter({ ...filter, tags: [...(filter?.tags ?? []), name] });
    }
  };
  useEffect(() => {
    openGeneration.current++;
    setOpening(null);
  }, [listRequest]);
  useEffect(() => {
    const generation = openGeneration;
    if (!target) return;
    if (target.id === null) {
      generation.current++;
      setOpening(null);
      setSelected(null);
      places?.forget("documents", DOCUMENTS_PLACE_KEY);
      return;
    }
    void loadReader(target.id, {
      ...(target.recall && { silentNotFound: true }),
    });
    return () => {
      generation.current++;
    };
  }, [target, loadReader, places]);
  const noVisible = searching && searchWait.empty;
  const hiddenProbeRead = useDocumentSearchHidden(
    !includeSupport && noVisible ? { query, tagFilter: filter } : skip,
    active && searching && !includeSupport && noVisible,
    holdLiveChanges,
  );
  const hiddenMatches = Boolean(hiddenProbeRead.value);
  useEffect(() => {
    if (selected !== null) return;
    const closedId = focusAfterClose.current;
    if (!closedId) return;
    focusAfterClose.current = null;
    if (navigator.current?.closest("[hidden]")) return;
    const row = [
      ...(navigator.current?.querySelectorAll<HTMLButtonElement>(
        "[data-document-row]",
      ) ?? []),
    ].find((button) => button.dataset.documentRow === closedId);
    (row ?? searchTrigger.current)?.focus();
  }, [selected]);
  const open = (id: string) => {
    void loadReader(id).then((opened) => {
      if (opened && view === "recent" && sort === "opened" && !holdLiveChanges)
        void recentRead.refresh();
    });
  };
  const followLink = (openLinkedRecord: () => void) => {
    const focused = page.current?.ownerDocument.activeElement;
    followedLink.current = focused instanceof HTMLElement ? focused : null;
    openLinkedRecord();
  };
  /** Runs a list action; a failure shows beside the list with Retry. */
  const listAction = (action: string, change: () => Promise<unknown>) => {
    setActionError(null);
    void change().catch((reason: unknown) =>
      setActionError({
        failure: describeFailure(reason, action),
        retry: () => listAction(action, change),
      }),
    );
  };
  /** Runs a reader action; a failure shows in the reader with Retry. */
  const readerAction = (action: string, change: () => Promise<unknown>) => {
    setReaderError(null);
    void change().catch((reason: unknown) =>
      setReaderError({
        failure: describeFailure(reason, action),
        retry: () => readerAction(action, change),
      }),
    );
  };
  const restore = (doc: DocumentSummary, index: number, occurrence: string) => {
    const origin = document.activeElement;
    // A grouped Document can occur earlier under another tag. Those copies
    // disappear too, so only surviving rows count before the activated one.
    if (tagRows) {
      const position = tagRows.findIndex(({ id }) => id === occurrence);
      index = tagRows
        .slice(0, position)
        .filter(({ doc: row }) => row.id !== doc.id).length;
    }
    listAction(`restore ${doc.heading}`, () =>
      documents.setTrashed(doc.id, false, crypto.randomUUID()).then(() => {
        setRestored(doc);
        if (trashSnapshotRef.current.filter === filter) {
          focusAfterRestore.current = {
            index,
            before: trashSnapshotRef.current.value,
            origin,
          };
        }
        void wrote();
      }),
    );
  };
  // Results always start at the top ("Titles"), wherever the list had been scrolled to.
  useLayoutEffect(() => {
    if (searching && listBody.current) listBody.current.scrollTop = 0;
  }, [searching]);
  // A word search lists title matches before Documents that match only inside.
  const titleHits = searching
    ? results.filter((doc) => matchesTitle(doc.heading, markQuery))
    : [];
  const bodyHits = searching
    ? results.filter((doc) => !matchesTitle(doc.heading, markQuery))
    : [];
  // Current work: Plan groups, Open tickets, then Instructions, with the two folds last.
  const groups = (work?.groups ?? []).map(({ plan, documents }) => ({
    key: plan?.id ?? "open-tickets",
    label: plan?.name ?? "Open tickets",
    documents,
  }));
  if (work?.instructions?.length)
    groups.push({
      key: "instructions",
      label: "Instructions",
      documents: work.instructions,
    });
  /** Groups and result parts the person has asked to see in full. */
  const [wholeLists, setWholeLists] = useState<ReadonlySet<string>>(new Set());
  /** A long list shows its first rows; the open Document is never left out. */
  const firstRows = (key: string, items: DocumentSummary[]) =>
    items.length <= FIRST_ROWS + 1 ||
    wholeLists.has(key) ||
    items.slice(FIRST_ROWS).some((doc) => doc.id === selected?.id)
      ? items
      : items.slice(0, FIRST_ROWS);
  const showMore = (key: string, items: DocumentSummary[]) => {
    const hidden = items.length - firstRows(key, items).length;
    const whole = wholeLists.has(key);
    if (!hidden && !whole) return null;
    return (
      <div className="documents-more">
        <Button
          variant="ghost"
          size="compact"
          aria-expanded={whole}
          onClick={() =>
            setWholeLists((keys) => {
              const next = new Set(keys);
              if (!next.delete(key)) next.add(key);
              return next;
            })
          }
        >
          {whole ? "Show fewer" : `Show ${formatCount(hidden)} more`}
        </Button>
      </div>
    );
  };
  const currentCount = groups.reduce(
    (sum, group) => sum + group.documents.length,
    0,
  );
  /** Recent's rows without the Documents the Pinned group already lists. */
  const unpinned = (items: DocumentSummary[]) =>
    items.filter((doc) => !groupPins.some((pin) => pin.id === doc.id));
  /** "Recent" over the rows below the Pinned group, so the two groups read apart. */
  const recentHeading = (items: DocumentSummary[]) =>
    groupPins.length > 0 && (
      <h2 className="documents-group">
        <DesktopIcon name="Clock" size={14} />
        Recent
        <Count>{unpinned(items).length}</Count>
      </h2>
    );
  /** Everything the arrow keys visit, in order: Documents, and the headers that fold them. */
  const rovingItems: string[] = [];
  const currentRows = groups.flatMap((group) =>
    groupedByTag
      ? group.documents
      : groupOpen(group.key)
        ? firstRows(group.key, group.documents)
        : [],
  );
  const scopeRows = showTrash
    ? trash
    : searching
      ? [...firstRows("titles", titleHits), ...bodyHits]
      : view === "current"
        ? [...groupPins, ...currentRows, ...finished.rows, ...unlinked.rows]
        : [...groupPins, ...unpinned(sorted ? all : recent)];
  const tagSections = groupedByTag
    ? groupLibraryRows(
        searching && !searchWait.ready && !hasKeptSearchResults
          ? []
          : scopeRows,
        (doc) => doc.id,
        tagDisplay.vocabulary?.tags.map(({ name }) => name) ?? [],
      )
    : null;
  const tagRows = tagSections?.groups.flatMap(({ key, items }) =>
    groupOpen(key)
      ? firstRows(key, items).map((doc) => ({
          doc,
          id: tagOccurrence(key, doc.id),
        }))
      : [],
  );
  const visibleRows = tagRows?.map(({ doc }) => doc) ?? scopeRows;
  if (tagSections) {
    for (const { key, items } of tagSections.groups) {
      rovingItems.push(`group:${key}`);
      if (groupOpen(key))
        rovingItems.push(
          ...firstRows(key, items).map((doc) => tagOccurrence(key, doc.id)),
        );
    }
  } else if (!showTrash && !searching && view === "current") {
    rovingItems.push(...groupPins.map((doc) => doc.id));
    for (const group of groups) {
      const key = group.key;
      rovingItems.push(`group:${key}`);
      if (groupOpen(key))
        rovingItems.push(...firstRows(key, group.documents).map((d) => d.id));
    }
    if (work && work.finished > 0) {
      rovingItems.push("group:finished");
      rovingItems.push(...finished.rows.map((doc) => doc.id));
    }
    if (work && work.unlinked > 0) {
      rovingItems.push("group:unlinked");
      rovingItems.push(...unlinked.rows.map((doc) => doc.id));
    }
  } else rovingItems.push(...visibleRows.map((doc) => doc.id));
  const roving = useGroupedListFocus(
    navigator,
    rovingItems,
    "documents-move",
    tagRows
      ? tagRows.find(({ doc }) => doc.id === selected?.id)?.id
      : selected?.id,
  );
  // The reader's place in the list as it shows now: a step goes to the neighbour in that order.
  // A Document the list shows twice (pinned, and in its Plan group) counts once, at its first row.
  const walkable = visibleRows.filter(
    (doc, index) => visibleRows.findIndex((d) => d.id === doc.id) === index,
  );
  const placeAt = selected
    ? walkable.findIndex((doc) => doc.id === selected.id)
    : -1;
  const reading: DocumentReading | null = selected && {
    expanded,
    onExpandedChange: (value) =>
      setPreference("openDocuments", value ? "expanded" : "split"),
    place: placeAt < 0 ? null : { index: placeAt + 1, total: walkable.length },
    previous: (placeAt > 0 && walkable[placeAt - 1]?.id) || null,
    next: (placeAt >= 0 && walkable[placeAt + 1]?.id) || null,
    focus: steppedWith.current,
    onFocused: () => {
      steppedWith.current = null;
    },
    onStep: (id, direction) => {
      steppedWith.current = direction;
      open(id);
    },
  };
  const commandDoc = tagRows
    ? tagRows.find(({ id }) => id === roving.focusedId)?.doc
    : visibleRows.find((doc) => doc.id === roving.focusedId);
  const commandId = commandDoc?.id ?? selected?.id ?? null;
  const commandArchivedInstruction = commandDoc
    ? Boolean(commandDoc.instruction_project?.archived)
    : readerArchivedInstruction;
  const commandPinned =
    commandId === selected?.id
      ? readerPinned
      : pins.some((doc) => doc.id === commandId);
  const setPin = useCallback(
    async (id: string, pinned: boolean) => {
      await documents.pin(id, pinned);
      await wrote({
        fills: [updateRead(documentRowRead, id, (row) => ({ ...row, pinned }))],
      });
    },
    [wrote],
  );
  const searchCommand = useCallback(() => {
    setSearchOpen(true);
    setShowTrash(false);
    queueMicrotask(() =>
      navigator.current
        ?.querySelector<HTMLInputElement>("input[type=search]")
        ?.focus(),
    );
  }, []);
  const pinCommand = useCallback(
    function pinDocument() {
      if (!commandId) return;
      void setPin(commandId, !commandPinned).catch((reason: unknown) =>
        setActionError({
          failure: describeFailure(reason, "pin the Document"),
          retry: pinDocument,
        }),
      );
    },
    [commandId, commandPinned, setPin],
  );
  const commands = useMemo<DocumentCommands>(
    () => ({
      search: searchCommand,
      pin:
        commandId &&
        !showTrash &&
        !commandArchivedInstruction &&
        (selected?.id !== commandId ||
          (!selected.trashed && canToggleReaderPin))
          ? pinCommand
          : null,
      pinned: commandPinned,
    }),
    [
      searchCommand,
      pinCommand,
      commandId,
      showTrash,
      commandArchivedInstruction,
      selected,
      commandPinned,
      canToggleReaderPin,
    ],
  );
  useEffect(() => {
    onCommandsChange?.(active ? commands : null);
    return () => onCommandsChange?.(null);
  }, [active, commands, onCommandsChange]);
  /** The dot between the parts of a row's meta line. */
  const separator = <span aria-hidden="true">·</span>;
  const renderedDocumentIds = new Set<string>();
  /** `grouped` rows sit under a header that names their Plan, so they do not repeat it. */
  const list = (
    items: DocumentSummary[],
    {
      mark = "",
      inTrash = false,
      grouped = false,
      passages = false,
      sectionKey,
      sectionTag,
    }: {
      mark?: string;
      inTrash?: boolean;
      grouped?: boolean;
      passages?: boolean;
      sectionKey?: string;
      sectionTag?: string | undefined;
    } = {},
  ) => (
    <ul className="document-list">
      {items.map((doc, index) => {
        const pinned = pins.some((p) => p.id === doc.id);
        const date = doc.updated_at ? listTime(doc.updated_at) : "";
        const activeGuide =
          !inTrash &&
          (currentGuideId === undefined
            ? doc.active_workflow_guide
            : currentGuideId === doc.id);
        const context =
          doc.role?.kind === "workflow_guide"
            ? activeGuide
              ? "Active workflow guide"
              : "Workflow guide"
            : doc.role?.kind === "instructions"
              ? doc.instruction_project
                ? `${doc.instruction_project.name}${doc.instruction_project.archived ? " (archived)" : ""} · ${instructionModeCopy(doc.instruction_mode ?? "append").state}`
                : "Workspace"
              : grouped
                ? groupRowContext(doc)
                : documentRowContext(doc);
        const occurrence = sectionKey
          ? tagOccurrence(sectionKey, doc.id)
          : doc.id;
        const duplicate = renderedDocumentIds.has(occurrence);
        renderedDocumentIds.add(occurrence);
        const row = roving.item(occurrence, duplicate);
        const snippet =
          (passages ||
            (sectionKey &&
              searching &&
              !matchesTitle(doc.heading, markQuery))) &&
          doc.snippet &&
          !sameText(doc.snippet, doc.heading)
            ? doc.snippet
            : "";
        const unread = doc.opened === false && !openedHere.has(doc.id);
        // A row with a passage hides its meta line; the button describes itself with it instead,
        // and the unread dot moves in front of the passage.
        const metaId = snippet
          ? `document-meta-${encodeURIComponent(occurrence)}`
          : undefined;
        const tags = tagDisplay
          .tagsFor(doc.tags ?? [])
          .filter(({ name }) => name !== sectionTag);
        const archivedInstruction = Boolean(doc.instruction_project?.archived);
        const dot = unread && (
          <span role="img" aria-label="Not opened yet">
            <StatusDot tone="unread" size={6} />
          </span>
        );
        return (
          // A row at ticket density (DL-06): the title, then one meta line
          // (origin, tags, date); the snippet only in search results.
          <DocumentRowMenu
            key={doc.id}
            id={doc.id}
            heading={doc.heading}
            trashed={inTrash}
            pinned={pinned}
            canTrash={
              doc.role?.kind !== "workflow_guide" && !archivedInstruction
            }
            canPin={!archivedInstruction}
            selected={selected?.id === doc.id}
            onOpen={() => open(doc.id)}
            onOpenGraph={openGraph ? () => openGraph(doc.id) : undefined}
            onTogglePin={() =>
              listAction(`${pinned ? "unpin" : "pin"} ${doc.heading}`, () =>
                setPin(doc.id, !pinned),
              )
            }
            onOpenTicket={onOpenTicket}
            onChanged={() => {
              void wrote();
            }}
            onFailure={(action, retry, reason) =>
              setActionError({
                failure: describeFailure(reason, action),
                retry,
              })
            }
          >
            <Item asChild variant="navigator">
              <li
                data-open={selected?.id === doc.id || undefined}
                data-pinned={pinned || undefined}
                data-library-tag-row
                data-has-tag-preview={
                  (tags.length > 0 && !snippet) || undefined
                }
                onKeyDown={handleLibraryRowTagNavigation}
              >
                <div className="document-list-content">
                  <button
                    type="button"
                    className="document-list-open"
                    aria-current={selected?.id === doc.id || undefined}
                    aria-describedby={metaId}
                    data-document-row={doc.id}
                    data-library-row-start
                    {...row}
                    aria-keyshortcuts={
                      row["aria-keyshortcuts"] +
                      (snippet ? " Enter" : " ArrowRight Enter")
                    }
                    onKeyDown={(event) => {
                      row.onKeyDown(event);
                      if (event.defaultPrevented) return;
                      if (
                        matchesShortcut(event, "documents-pin") &&
                        !inTrash &&
                        !archivedInstruction
                      ) {
                        event.preventDefault();
                        listAction(
                          `${pinned ? "unpin" : "pin"} ${doc.heading}`,
                          () => setPin(doc.id, !pinned),
                        );
                      } else if (event.key === "Enter") {
                        event.preventDefault();
                        open(doc.id);
                      }
                    }}
                    onClick={() => open(doc.id)}
                  >
                    <span className="document-list-title">
                      {highlight(doc.heading, mark)}
                    </span>
                  </button>
                  <p className="document-list-meta" id={metaId}>
                    <span className="document-list-context">
                      {!snippet && dot}
                      {date && doc.updated_at && (
                        <Tooltip content={formatDateTime(doc.updated_at)}>
                          <time
                            className="document-list-date"
                            dateTime={doc.updated_at}
                            {...(!snippet && {
                              tabIndex: -1,
                              "data-library-row-time": "",
                            })}
                          >
                            {date}
                          </time>
                        </Tooltip>
                      )}
                      {date && context && separator}
                      {context && <span className="truncate">{context}</span>}
                      {doc.origin_ticket && (
                        <>
                          {(date || context) && separator}
                          <span className="document-origin">
                            Update details
                          </span>
                          {separator}
                          <span className="document-origin">
                            {doc.origin_ticket}
                          </span>
                        </>
                      )}
                    </span>
                    {snippet ? (
                      tags.length > 0 && (
                        <span>{tags.map((tag) => tag.name).join(", ")}</span>
                      )
                    ) : (
                      <LibraryRowTags
                        tags={tags}
                        tagActionLabel={(name) =>
                          `Show Documents tagged ${name}`
                        }
                        onTagClick={filterByTag}
                      />
                    )}
                  </p>
                  {snippet && (
                    <p className="document-snippet">
                      {dot}
                      {highlight(snippet, mark)}
                    </p>
                  )}
                </div>
                {inTrash ? (
                  <Button
                    variant="outline"
                    size="sm"
                    data-restore
                    tabIndex={-1}
                    disabled={archivedInstruction}
                    aria-label={`Restore ${doc.heading}`}
                    onClick={() => restore(doc, index, occurrence)}
                  >
                    Restore
                  </Button>
                ) : (
                  <span className="document-list-pin">
                    <IconButton
                      tabIndex={-1}
                      disabled={archivedInstruction}
                      label={`${pinned ? "Unpin" : "Pin"} ${doc.heading}`}
                      shortcut={shortcutLabel("documents-pin")}
                      aria-pressed={pinned}
                      onClick={() =>
                        listAction(
                          `${pinned ? "unpin" : "pin"} ${doc.heading}`,
                          () => setPin(doc.id, !pinned),
                        )
                      }
                    >
                      <DesktopIcon name="Pin" size={14} />
                    </IconButton>
                  </span>
                )}
              </li>
            </Item>
          </DocumentRowMenu>
        );
      })}
    </ul>
  );
  // The field says how many Documents match once that is known; "50+" while more can follow.
  const searchTotal =
    searching && searchWait.ready && results.length > 0
      ? `${results.length}${searchRead.more ? "+" : ""}`
      : undefined;
  const activeBrowseWait = showTrash
    ? trashWait
    : searching
      ? searchWait
      : view === "current"
        ? workWait
        : sorted
          ? allWait
          : recentWait;
  const chooseSupport = (checked: boolean) => {
    setIncludeSupport(checked);
  };
  const chooseSort = (value: string) => {
    if (value !== "opened" && value !== "updated" && value !== "title") return;
    if (value === sort) return;
    setPreference("documentsSort", value);
  };
  const groupHeader = (
    key: string,
    label: string,
    count: number,
    open: boolean,
  ) => (
    <GroupHeader
      label={
        <Tooltip content={label} overflowOnly>
          <span className="documents-group-name">{label}</span>
        </Tooltip>
      }
      count={count}
      open={open}
      onOpenChange={(next) => setGroupOpen(key, next)}
      roving={roving.item(`group:${key}`)}
    />
  );
  /** One group of word-search results: its name and count, then its rows. */
  const searchGroup = (
    label: string,
    items: DocumentSummary[],
    titles: boolean,
  ) =>
    items.length > 0 && (
      <section aria-label={label} className="documents-search-group">
        <h2 className="documents-search-heading">
          {label} <Count>{items.length}</Count>
        </h2>
        {list(titles ? firstRows("titles", items) : items, {
          mark: markQuery,
          passages: !titles,
        })}
        {titles && showMore("titles", items)}
      </section>
    );
  const pagedWorkRows = (page: typeof finished, noun: string) => {
    // The page exposes only visible rows. Count them in order alongside the groups above.
    const rows = list(page.rows);
    return (
      <PagedGroupBody page={page} noun={noun} loadingText="Loading Documents…">
        {() => rows}
      </PagedGroupBody>
    );
  };
  const pinnedSection = !groupedByTag &&
    !showTrash &&
    !searching &&
    (groupPins.length > 0 || pinsWait.failure !== null) && (
      <section aria-label="Pinned">
        <h2 className="documents-group">
          <DesktopIcon name="Pin" size={14} />
          Pinned
          {groupPins.length > 0 && <Count>{groupPins.length}</Count>}
        </h2>
        {pinsWait.failure && (
          <FailureAlert
            size="compact"
            failure={pinsWait.failure}
            onRetry={retryPins}
          />
        )}
        {list(groupPins)}
        {pinsRead.more && (
          <Pager
            noun="pinned Documents"
            loading={pinsRead.loadingMore}
            onMore={showMorePins}
          />
        )}
      </section>
    );
  // Render pinned rows first so their copies in Current work come second.
  const currentWorkSection = !groupedByTag &&
    view === "current" &&
    !showTrash &&
    !searching && (
      <section aria-label="Current work">
        {workWait.failure && work === null ? (
          <FailureState
            failure={workWait.failure}
            onRetry={() => void workWait.retry()}
          />
        ) : (
          <>
            {workWait.failure && (
              <FailureAlert
                size="compact"
                failure={workWait.failure}
                onRetry={() => void workWait.retry()}
              />
            )}
            {work === null
              ? workWait.placeholder && (
                  <ListLoading label="Loading Documents…" />
                )
              : workWait.empty && (
                  <EmptyState
                    icon={<DesktopIcon name="FileText" />}
                    title={
                      filter
                        ? "No matching Documents"
                        : emptyCopy("documents-all").title
                    }
                    description={
                      filter
                        ? "Change or clear a filter."
                        : emptyCopy("documents-all").sentence
                    }
                  />
                )}
          </>
        )}
        {groups.map(({ key, label, documents }) => {
          const open = groupOpen(key);
          return (
            <div key={key} className="documents-group-block">
              {groupHeader(key, label, documents.length, open)}
              {open &&
                list(firstRows(key, documents), {
                  grouped: key !== "instructions",
                })}
              {open && showMore(key, documents)}
            </div>
          );
        })}
        {work !== null && (work.finished > 0 || work.unlinked > 0) && (
          <div className="documents-folds">
            {work.finished > 0 && (
              <div className="documents-group-block">
                {groupHeader(
                  "finished",
                  "Finished work",
                  work.finished,
                  finishedOpen,
                )}
                {pagedWorkRows(finished, "Documents of finished work")}
              </div>
            )}
            {work.unlinked > 0 && (
              <div className="documents-group-block">
                {groupHeader(
                  "unlinked",
                  "No Plan or ticket",
                  work.unlinked,
                  unlinkedOpen,
                )}
                {pagedWorkRows(unlinked, "Documents with no Plan or ticket")}
              </div>
            )}
          </div>
        )}
      </section>
    );
  const tagPinsMore = !showTrash && !searching && pinsRead.more;
  const tagPageRead = showTrash
    ? trashRead
    : searching
      ? searchRead
      : view === "recent"
        ? sorted
          ? allRead
          : recentRead
        : null;
  const tagPageMore = tagPageRead?.more ?? false;
  const tagPageLoadingMore = tagPageRead?.loadingMore ?? false;
  const tagCurrent = !showTrash && !searching && view === "current";
  const tagTotalPartial =
    tagPageMore ||
    tagPinsMore ||
    (tagCurrent &&
      Boolean(
        work &&
        (finished.rows.length < work.finished ||
          unlinked.rows.length < work.unlinked),
      ));
  const tagReady =
    activeBrowseWait.value !== undefined ||
    (!showTrash && !searching && pinsWait.value !== undefined);
  const groupedFailures = [
    ...(showTrash
      ? [trashWait]
      : searching
        ? [searchWait]
        : [
            pinsWait,
            view === "current" ? workWait : sorted ? allWait : recentWait,
            ...(view === "recent" ? [workWait] : []),
          ]),
  ].filter(
    (
      wait,
    ): wait is typeof wait & { failure: NonNullable<typeof wait.failure> } =>
      wait.failure !== null,
  );
  const tagSectionList = tagSections && tagReady && (
    <section
      aria-label={showTrash ? "Trash" : "Documents grouped by tag"}
      ref={showTrash ? trashList : undefined}
    >
      {groupedFailures.map((wait, index) => (
        <FailureAlert
          key={index}
          size="compact"
          failure={wait.failure}
          onRetry={() => (wait === pinsWait ? retryPins() : void wait.retry())}
        />
      ))}
      <p className="px-4 py-2 text-xs text-muted-foreground" role="status">
        {tagSections.total} {tagSections.total === 1 ? "Document" : "Documents"}
        {tagTotalPartial ? " shown" : ""}
      </p>
      {tagSections.total === 0 && !tagTotalPartial && (
        <EmptyState
          icon={<DesktopIcon name="SearchX" />}
          title="No matching Documents"
          {...(searching &&
            !includeSupport &&
            hiddenMatches && {
              description: "Update details are hidden, and some match.",
              action: (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => chooseSupport(true)}
                >
                  Show update details
                </Button>
              ),
            })}
        />
      )}
      {tagSections.groups.map(({ key, label, tag, items }) => (
        <div key={key} className="documents-group-block">
          {groupHeader(key, label, items.length, groupOpen(key))}
          {groupOpen(key) &&
            list(firstRows(key, items), {
              sectionKey: key,
              sectionTag: tag,
              mark: markQuery,
              inTrash: showTrash,
            })}
          {groupOpen(key) && showMore(key, items)}
        </div>
      ))}
      {tagPinsMore && (
        <Pager
          noun="pinned Documents"
          loading={pinsRead.loadingMore}
          onMore={showMorePins}
        />
      )}
      {tagPageMore && tagPageRead && (
        <Pager
          noun="Documents"
          loading={tagPageLoadingMore}
          onMore={() => void tagPageRead.showMore()}
        />
      )}
      {tagCurrent && work && work.finished > 0 && (
        <PagedGroupBody
          page={finished}
          noun="Documents of finished work"
          loadingText="Loading Documents…"
        >
          {() => null}
        </PagedGroupBody>
      )}
      {tagCurrent && work && work.unlinked > 0 && (
        <PagedGroupBody
          page={unlinked}
          noun="Documents with no Plan or ticket"
          loadingText="Loading Documents…"
        >
          {() => null}
        </PagedGroupBody>
      )}
    </section>
  );
  const optionsMenu = (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="Display">
          <DesktopIcon name="MoreHorizontal" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={4} data-library-overlay>
        <LibraryTagDisplayOptions
          grouped={groupedByTag}
          onChange={setGroupedByTag}
          defaultLabel={
            showTrash || view === "recent" || searching
              ? "Default grouping"
              : "Group by Plan"
          }
        />
        {!searchOpen && !showTrash && (
          <>
            <DropdownMenuSeparator />
            {view === "recent" && (
              <>
                <DropdownMenuGroup>
                  <DropdownMenuLabel>Sort by</DropdownMenuLabel>
                  <DropdownMenuRadioGroup
                    value={sort}
                    onValueChange={chooseSort}
                  >
                    <DropdownMenuRadioItem value="opened">
                      <DesktopIcon name="Clock" />
                      Recently opened
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="updated">
                      <DesktopIcon name="History" />
                      Recently updated
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="title">
                      <DesktopIcon name="ArrowDownAZ" />
                      Title
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuGroup>
                <DropdownMenuSeparator />
              </>
            )}
            <DropdownMenuCheckboxItem
              keepOpen={false}
              checked={includeSupport}
              onCheckedChange={chooseSupport}
            >
              <DesktopIcon name="FileText" />
              Show update details
            </DropdownMenuCheckboxItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              onSelect={() => {
                setQuery("");
                setSearchOpen(false);
                setRestored(null);
                setShowTrash(true);
              }}
            >
              <DesktopIcon name="Trash2" />
              Trash
              {work && <Count className="ml-auto">{work.trashed}</Count>}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
  const renderDocumentsBucket = (
    sectionLabel: string,
    emptyKey: "documents-all" | "documents-recent",
    pagerNoun: string,
    read: typeof allRead,
    wait: typeof allWait,
    items: DocumentSummary[],
  ) => (
    <section aria-label={sectionLabel}>
      {recentHeading(items)}
      {wait.failure && wait.value === undefined ? (
        <FailureState
          failure={wait.failure}
          onRetry={() => void wait.retry()}
        />
      ) : (
        <>
          {wait.failure && (
            <FailureAlert
              size="compact"
              failure={wait.failure}
              onRetry={() => void wait.retry()}
            />
          )}
          {wait.placeholder ? (
            <ListLoading label="Loading Documents…" />
          ) : (
            wait.empty && (
              <EmptyState
                icon={<DesktopIcon name="FileText" />}
                title={
                  filter ? "No matching Documents" : emptyCopy(emptyKey).title
                }
                description={
                  filter
                    ? "Change or clear a filter."
                    : emptyCopy(emptyKey).sentence
                }
              />
            )
          )}
          {list(unpinned(items))}
          {read.more && (
            <Pager
              noun={pagerNoun}
              loading={read.loadingMore}
              onMore={() => void read.showMore()}
            />
          )}
        </>
      )}
    </section>
  );
  return (
    // The page stays mounted while another is shown; its entrance (enter.ts)
    // plays again each time it comes back from `hidden`.
    <div
      className="documents-page"
      data-own-entrance=""
      data-reading={selected !== null || opening !== null || undefined}
      data-expanded={expanded || undefined}
      ref={page}
      onScrollCapture={(event) => {
        const reader = event.target;
        const kept = places?.recall("documents", DOCUMENTS_PLACE_KEY);
        if (
          active &&
          selected &&
          reader instanceof HTMLElement &&
          reader.classList.contains("document-main")
        )
          places?.remember("documents", DOCUMENTS_PLACE_KEY, {
            open: selected.id,
            // A rename saved in the reader is newer than `selected`.
            title: kept?.open === selected.id ? kept.title : selected.title,
            scroll: reader.scrollTop,
          });
      }}
    >
      <div
        className="documents-list-view"
        ref={navigator}
        onKeyDown={(event) => {
          if (
            matchesShortcut(event, "documents-search") &&
            !(
              event.target instanceof HTMLElement &&
              event.target.closest("input, textarea, [contenteditable]")
            )
          ) {
            event.preventDefault();
            event.stopPropagation();
            searchCommand();
          }
        }}
        onKeyDownCapture={(event) => {
          if (
            event.key === "Escape" &&
            searchOpen &&
            ((!selected && !opening) ||
              event.target instanceof HTMLInputElement) &&
            !isLibraryRowTagEscape(event.target)
          ) {
            event.preventDefault();
            event.stopPropagation();
            setSearchOpen(false);
            setQuery("");
            restoreSearchFocus.current = true;
          }
        }}
      >
        <div className="documents-list-head" {...enter(0)}>
          <PaneHeader
            title={showTrash ? "Trash" : "Documents"}
            leading={
              showTrash ? (
                <ReturnCrumb
                  origin="Documents"
                  onReturn={() => {
                    setShowTrash(false);
                    setRestored(null);
                  }}
                />
              ) : undefined
            }
            titleEditor={
              searchOpen ? (
                <NavigatorSearch
                  clearIconSize={16}
                  aria-label="Search Documents"
                  placeholder="Search Documents…"
                  value={query}
                  count={searchTotal}
                  onValueChange={(value) => {
                    setQuery(value);
                  }}
                />
              ) : showTrash ? undefined : (
                <>
                  <h1 className="sr-only">Documents</h1>
                  <SegmentedControl
                    aria-label="Documents view"
                    value={view}
                    onValueChange={(value) => {
                      setPreference("documentsView", value);
                      setRestored(null);
                    }}
                    options={[
                      {
                        value: "current",
                        label: "Current work",
                        ...(work ? { count: currentCount } : {}),
                      },
                      { value: "recent", label: "Recent" },
                    ]}
                  />
                </>
              )
            }
            // While searching, the field takes the whole header (the board's L2).
            actions={
              <>
                {!searchOpen && (
                  <>
                    <IconButton
                      ref={searchTrigger}
                      label="Search Documents"
                      shortcut={shortcutLabel("documents-search")}
                      aria-keyshortcuts={ariaKeyShortcuts("documents-search")}
                      onClick={() => {
                        setSearchOpen(true);
                        setShowTrash(false);
                      }}
                    >
                      <DesktopIcon name="Search" />
                    </IconButton>
                    {onCapture && (
                      <IconButton
                        label="New Document"
                        shortcut={shortcutLabel("capture")}
                        aria-keyshortcuts={ariaKeyShortcuts("capture")}
                        onClick={onCapture}
                      >
                        <DesktopIcon name="Plus" />
                      </IconButton>
                    )}
                  </>
                )}
                <LibraryTagFilterMenu
                  collection="documents"
                  filter={filter}
                  onChange={chooseFilter}
                />
                {optionsMenu}
              </>
            }
          ></PaneHeader>
        </div>
        {filter && (
          <div
            className="documents-filters flex-wrap"
            aria-label="Applied filters"
          >
            <LibraryTagFilterChips
              filter={filter}
              vocabulary={tagDisplay.vocabulary}
              onChange={chooseFilter}
            />
          </div>
        )}
        {showTrash && restored && (
          <p role="status" className="documents-restored">
            Restored {restored.heading}.
            <Button
              ref={restoredOpen}
              variant="link"
              size="inline"
              onClick={() => open(restored.id)}
            >
              Open
            </Button>
          </p>
        )}
        {actionError && (
          <FailureAlert
            size="compact"
            failure={actionError.failure}
            onRetry={actionError.retry}
          />
        )}
        <div
          className="documents-list-body"
          ref={listBody}
          onPointerEnter={() => setHovered(true)}
          onPointerLeave={() => setHovered(false)}
          onFocusCapture={() => setListFocused(true)}
          onBlurCapture={(event) => {
            if (!event.currentTarget.contains(event.relatedTarget))
              setListFocused(false);
          }}
          {...enter(1)}
        >
          {groupedByTag ? (
            activeBrowseWait.failure &&
            activeBrowseWait.value === undefined &&
            !tagReady ? (
              <FailureState
                failure={activeBrowseWait.failure}
                onRetry={() => void activeBrowseWait.retry()}
              />
            ) : (
              (tagSectionList ??
              (activeBrowseWait.placeholder ? (
                <ListLoading label="Loading Documents…" />
              ) : null))
            )
          ) : showTrash ? (
            <section ref={trashList} aria-label="Trash">
              {trashWait.failure && trashWait.value === undefined ? (
                <FailureState
                  failure={trashWait.failure}
                  onRetry={() => void trashWait.retry()}
                />
              ) : (
                <>
                  {trashWait.failure && (
                    <FailureAlert
                      size="compact"
                      failure={trashWait.failure}
                      onRetry={() => void trashWait.retry()}
                    />
                  )}
                  {trashWait.placeholder ? (
                    <ListLoading label="Loading Trash…" />
                  ) : (
                    trashWait.empty && (
                      <EmptyState
                        icon={<DesktopIcon name="Trash2" />}
                        title={emptyCopy("documents-trash").title}
                        description={emptyCopy("documents-trash").sentence}
                        action={
                          <Button
                            variant="outline"
                            size="sm"
                            onClick={() => setShowTrash(false)}
                          >
                            Browse Documents
                          </Button>
                        }
                      />
                    )
                  )}
                  {list(trash, { inTrash: true })}
                  {trashRead.more && (
                    <Pager
                      noun="Documents in Trash"
                      loading={trashRead.loadingMore}
                      onMore={() => void trashRead.showMore()}
                    />
                  )}
                </>
              )}
            </section>
          ) : searching ? (
            <section aria-label="Search results">
              {searchWait.failure && searchRead.value === undefined ? (
                <FailureState
                  failure={searchWait.failure}
                  onRetry={() => void searchWait.retry()}
                />
              ) : (
                <>
                  {searchWait.failure && (
                    <FailureAlert
                      size="compact"
                      failure={searchWait.failure}
                      onRetry={() => void searchWait.retry()}
                    />
                  )}
                  {searchWait.placeholder ? (
                    <p
                      role="status"
                      className="px-4 py-2 text-xs text-muted-foreground"
                    >
                      Searching Documents…
                    </p>
                  ) : searchWait.empty ? (
                    <EmptyState
                      icon={<DesktopIcon name="SearchX" />}
                      title={`No Documents match “${query.trim()}”`}
                      description={
                        !includeSupport && hiddenMatches
                          ? "Update details are hidden, and some match."
                          : filter
                            ? "Try another word or change the filters."
                            : "Try another word, or clear the search."
                      }
                      action={
                        !includeSupport && hiddenMatches ? (
                          <Button
                            variant="outline"
                            size="sm"
                            onClick={() => chooseSupport(true)}
                          >
                            Show update details
                          </Button>
                        ) : undefined
                      }
                    />
                  ) : (
                    results.length > 0 && (
                      <>
                        <p role="status" className="sr-only">
                          {results.length === 1
                            ? "1 result"
                            : `${results.length} results`}
                          {`: ${[
                            titleHits.length > 0 &&
                              `${titleHits.length} in titles`,
                            bodyHits.length > 0 &&
                              `${bodyHits.length} inside Documents`,
                          ]
                            .filter(Boolean)
                            .join(", ")}`}
                        </p>
                        {searchGroup("Titles", titleHits, true)}
                        {searchGroup("Inside Documents", bodyHits, false)}
                      </>
                    )
                  )}
                  {searchRead.more && (
                    <Pager
                      noun="results"
                      loading={searchRead.loadingMore}
                      onMore={() => void searchRead.showMore()}
                    />
                  )}
                </>
              )}
            </section>
          ) : (
            <>
              {pinnedSection}
              {view === "current" ? (
                currentWorkSection
              ) : sorted ? (
                <>
                  {workWait.failure && (
                    <FailureAlert
                      size="compact"
                      failure={workWait.failure}
                      onRetry={() => void workWait.retry()}
                    />
                  )}
                  {renderDocumentsBucket(
                    "All Documents",
                    "documents-all",
                    "Documents",
                    allRead,
                    allWait,
                    all,
                  )}
                </>
              ) : (
                <>
                  {workWait.failure && (
                    <FailureAlert
                      size="compact"
                      failure={workWait.failure}
                      onRetry={() => void workWait.retry()}
                    />
                  )}
                  {renderDocumentsBucket(
                    "Recently opened",
                    "documents-recent",
                    "recent Documents",
                    recentRead,
                    recentWait,
                    recent,
                  )}
                </>
              )}
            </>
          )}
        </div>
      </div>
      {opening && (
        <article className="document-workspace" aria-label="Document reader">
          <header className="document-bar">
            <span className="document-return">
              <Button
                variant="ghost"
                size="sm"
                aria-label={backLabel}
                onClick={() => {
                  openGeneration.current++;
                  setOpening(null);
                  onDocumentClose?.();
                }}
              >
                <DesktopIcon name="ArrowLeft" />
                {backLabel.replace(/^Back to /, "")}
              </Button>
            </span>
            <span className="document-crumb-title">Document</span>
          </header>
          {opening.failure ? (
            <FailureState
              failure={opening.failure}
              onRetry={() => open(opening.id)}
            />
          ) : (
            <WaitingGate when={slowOpening}>
              <EmptyState role="status" description="Opening Document…" />
            </WaitingGate>
          )}
        </article>
      )}
      {selected && (
        <Reader
          key={selected.id}
          initial={selected}
          onAction={readerAction}
          {...(reading && { reading })}
          active={active}
          pinned={readerPinned}
          pinDisabled={!canToggleReaderPin}
          onTogglePin={() =>
            readerAction(
              readerPinned ? "unpin the Document" : "pin the Document",
              () => setPin(selected.id, !readerPinned),
            )
          }
          onOpenDocument={open}
          onSaved={(doc) => {
            // The place names the Document as saved, for Settings' way back.
            const kept = places?.recall("documents", DOCUMENTS_PLACE_KEY);
            if (kept?.open === doc.id)
              places?.remember("documents", DOCUMENTS_PLACE_KEY, {
                ...kept,
                title: doc.title,
              });
          }}
          closeRequest={(listRequest ?? 0) + readerCloseRequest}
          backLabel={backLabel}
          preferReturnCrumb={preferReturnCrumb}
          {...(openGraph ? { onOpenGraph: openGraph } : {})}
          onOpenPlan={(id) => followLink(() => onOpenPlan(id))}
          onOpenTicket={(reference) =>
            followLink(() => onOpenTicket(reference))
          }
          onClose={() => {
            focusAfterClose.current = selected.id;
            setSelected(null);
            onDocumentClose?.();
          }}
        >
          {({ trashed }) => (
            <>
              {readerError && (
                <FailureAlert
                  size="compact"
                  failure={readerError.failure}
                  onRetry={readerError.retry}
                />
              )}
              {!trashed && selected.origin_brief && !selected.kept && (
                <Button
                  onClick={() =>
                    readerAction("keep it in Documents", () =>
                      documents
                        .keep(selected.id, crypto.randomUUID())
                        .then((doc) => {
                          setSelected(doc);
                          setKeptId(doc.id);
                          void wrote();
                        }),
                    )
                  }
                >
                  Keep in Documents
                </Button>
              )}
              {keptId === selected.id && selected.kept && (
                // The Visibility row says it; this only announces the change.
                <p role="status" className="sr-only">
                  Kept in Documents.
                </p>
              )}
            </>
          )}
        </Reader>
      )}
      {!selected && !opening && !activeBrowseWait.empty && (
        <div className="knowledge-document-home">
          <EmptyState
            anchor="center"
            icon={<DesktopIcon name="FileText" size="inherit" />}
            title="Choose a Document"
            action={
              onCapture && (
                <Button variant="outline" size="compact" onClick={onCapture}>
                  <DesktopIcon name="Plus" size={14} />
                  New Document
                </Button>
              )
            }
          />
        </div>
      )}
      {capture && (
        <DocumentEditor
          initial={null}
          currentTicket={currentTicket}
          onClose={onCaptureClose}
        />
      )}
    </div>
  );
}
