import { instructionModeCopy } from "@/features/instructions/mode-copy";
import { emptyCopy } from "@/lib/empty-copy";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { Count } from "@/components/ui/count";
import { NavigatorSearch } from "@/components/ui/navigator";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import {
  useGroupFolds,
  useGroupedListFocus,
  usePagedGroup,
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
import { formatDateTime, listTime } from "@/lib/format";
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
import { Button } from "@/components/ui/button";
import { enter } from "@/components/ui/enter";
import {
  ArrowDownAZ,
  ArrowLeft,
  Clock,
  FileText,
  History,
  MoreHorizontal,
  Pin,
  Plus,
  Search,
  SearchX,
  Trash2,
} from "lucide-react";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  documents,
  type CurrentWork,
  type Document,
  type DocumentSummary,
  type DocumentSearchResult,
} from "./api";
import { DocumentEditor, type DocumentReading } from "./DocumentEditor";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { skip, updateRead, useRead, useWrote } from "@/lib/workspace-reads";
import { useWaitingDelay } from "@/lib/waiting";
import { documentRowRead } from "./document-row-read";
import { toFailure } from "@/lib/api/bridge-failure";
import type { PlaceStore } from "@/app/navigation";
import { DOCUMENTS_PLACE_KEY } from "./documents-place";
import { WorkflowGuideReader } from "@/features/instructions/WorkflowGuideDocument";

/**
 * Every page from the first up to `offset`, in order: "Show 50 more" appends
 * a page instead of replacing the list (P17).
 */
async function upTo<T>(offset: number, page: (at: number) => Promise<T[]>) {
  const offsets = Array.from({ length: offset / 50 + 1 }, (_, i) => i * 50);
  return (await Promise.all(offsets.map(page))).flat();
}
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
  const [groupPins, setGroupPins] = useState<DocumentSummary[]>([]);
  const engaged = useRef(false);
  const pendingBrowse = useRef<{
    recent: DocumentSummary[];
    pins: DocumentSummary[];
    /** Absent when Current work could not be read: the last one stays. */
    work: CurrentWork | null;
  } | null>(null);
  const releaseBrowse = (
    nextFocus: EventTarget | null = document.activeElement,
  ) => {
    if (
      engaged.current ||
      (nextFocus instanceof Node && navigator.current?.contains(nextFocus))
    )
      return;
    const pending = pendingBrowse.current;
    if (pending) {
      setRecent(pending.recent);
      setGroupPins(pending.pins);
      if (pending.work) setWork(pending.work);
      pendingBrowse.current = null;
    }
  };
  const tagDisplay = useLibraryTagDisplay("documents", active);
  const [recent, setRecent] = useState<DocumentSummary[]>([]);
  const [pins, setPins] = useState<DocumentSummary[]>([]);
  const [trash, setTrash] = useState<DocumentSummary[]>([]);
  const [trashOffset, setTrashOffset] = useState(0);
  // What Documents opens on, and the order of Recent, are kept on this computer.
  const {
    documentsView: view,
    documentsSort: sort,
    openDocuments,
  } = usePreferences();
  const expanded = openDocuments === "expanded";
  const [showTrash, setShowTrash] = useState(false);
  const sorted = view === "recent" && sort !== "opened";
  const [work, setWork] = useState<CurrentWork | null>(null);
  // The badge can move while the navigator holds the existing row order.
  const [currentGuideId, setCurrentGuideId] = useState<string | null>();
  // Plan groups, Open tickets and Instructions start open. The two folds of old work start closed.
  const { isOpen: groupOpen, setOpen: setGroupOpen } =
    useGroupFolds("documentGroups");
  const finishedOpen = groupOpen("finished", false);
  const unlinkedOpen = groupOpen("unlinked", false);
  const [all, setAll] = useState<DocumentSummary[]>([]);
  const [allOffset, setAllOffset] = useState(0);
  const [allLoaded, setAllLoaded] = useState(false);
  const [selected, setSelected] = useState<Document | null>(null);
  // Documents stays mounted while hidden, but a hidden reader loses its scroll.
  // The place says which Document is open and how far it is scrolled.
  const openNow = useRef(selected);
  openNow.current = selected;
  useLayoutEffect(() => {
    if (!active) return;
    const open = openNow.current;
    const place = places?.recall("documents", DOCUMENTS_PLACE_KEY);
    if (!open) {
      if (place?.open) places?.forget("documents", DOCUMENTS_PLACE_KEY);
      return;
    }
    if (place?.open !== open.id) {
      places?.remember("documents", DOCUMENTS_PLACE_KEY, {
        open: open.id,
        title: open.title,
        scroll: 0,
      });
      return;
    }
    const reader = page.current?.querySelector(".document-main");
    if (reader) reader.scrollTop = place.scroll;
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
  const [browseLoaded, setBrowseLoaded] = useState(false);
  const [searchKey, setSearchKey] = useState("");
  const [trashLoaded, setTrashLoaded] = useState(false);
  const [includeSupport, setIncludeSupport] = useState(false);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<LibraryTagFilter>();
  const [groupedByTag, setGroupedByTag] = useState(false);
  const searching = query.trim() !== "";
  const [results, setResults] = useState<DocumentSearchResult[]>([]);
  const changeVersion = useWorkspaceChange();
  const [offset, setOffset] = useState(0);
  const desiredSearchKey = JSON.stringify([
    query,
    filter,
    offset,
    includeSupport,
  ]);
  const [recentOffset, setRecentOffset] = useState(0);
  const [pinOffset, setPinOffset] = useState(0);
  // The list's failure: a load replaces the list, an action shows beside it.
  const [listError, setListError] = useState<{
    failure: FailureDescription;
    kind: "load" | "action";
    retry: () => void;
  } | null>(null);
  // The reader's failure (pin, keep, tags), shown in the reader only.
  const [readerError, setReaderError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const retryLoad = useCallback(() => setAttempt((value) => value + 1), []);
  const failLoad = useCallback(
    (reason: unknown, things: string) =>
      setListError({
        failure: describeFailure(reason, `load ${things}`),
        kind: "load",
        retry: retryLoad,
      }),
    [retryLoad],
  );
  const [keptId, setKeptId] = useState<string | null>(null);
  // The Document last restored from Trash, said where the Include toggle sits
  // outside Trash, so nothing moves.
  const [restored, setRestored] = useState<DocumentSummary | null>(null);
  // The Trash row whose Restore takes focus once the list reloads.
  const focusAfterRestore = useRef<{
    index: number;
    request: number;
    origin: Element | null;
  } | null>(null);
  const trashGeneration = useRef(0);
  const appliedTrashGeneration = useRef(0);
  const trashList = useRef<HTMLElement>(null);
  const restoredOpen = useRef<HTMLButtonElement>(null);
  // Only mention hidden Activity details when including them would actually find something.
  const [hiddenProbe, setHiddenProbe] = useState({ key: "", found: false });
  const refreshRequest = useRef(0);
  const browseInputs = useMemo(
    () => ({ active, recentOffset, pinOffset, includeSupport, filter }),
    [active, recentOffset, pinOffset, includeSupport, filter],
  );
  const trashInputs = useMemo(
    () => ({ active: active && showTrash, trashOffset, filter }),
    [active, showTrash, trashOffset, filter],
  );
  const currentBrowse = useRef(browseInputs);
  const currentTrash = useRef(trashInputs);
  // An open or write may finish after the navigator's inputs have changed.
  useLayoutEffect(() => {
    currentBrowse.current = browseInputs;
    currentTrash.current = trashInputs;
  }, [browseInputs, trashInputs]);
  const shownBrowse = useRef<typeof browseInputs | null>(null);
  const refresh = useCallback(() => {
    const inputs = currentBrowse.current;
    const { active, recentOffset, pinOffset, includeSupport, filter } = inputs;
    if (!active) return Promise.resolve();
    const request = ++refreshRequest.current;
    const isCurrent = () =>
      request === refreshRequest.current && inputs === currentBrowse.current;
    // Current work is read on its own: its failure must not hide Recent and Pinned.
    const workRead = documents.currentWork(includeSupport, filter).then(
      (value) => ({ value }),
      (reason: unknown) => ({ reason }),
    );
    return Promise.all([
      upTo(recentOffset, (at) => documents.recent(at, includeSupport, filter)),
      upTo(pinOffset, (at) => documents.pins(at, filter)),
      workRead,
    ])
      .then(([r, p, read]) => {
        // A newer refresh owns the answer, whether this one succeeded or failed.
        if (!isCurrent()) return;
        const w = "value" in read ? read.value : null;
        if (w)
          setCurrentGuideId(
            w.instructions?.find((doc) => doc.active_workflow_guide)?.id ??
              null,
          );
        setPins(p);
        // Rows hold still while the person is on the list, but only for a background
        // refresh. Filters, Show update details and Show more apply at once.
        const shown = shownBrowse.current;
        const background =
          shown?.includeSupport === includeSupport &&
          shown.filter === filter &&
          shown.recentOffset === recentOffset &&
          shown.pinOffset === pinOffset;
        if (
          background &&
          navigator.current?.querySelector("[data-document-row]") &&
          (engaged.current ||
            navigator.current?.contains(document.activeElement))
        ) {
          pendingBrowse.current = { recent: r, pins: p, work: w };
        } else {
          shownBrowse.current = inputs;
          pendingBrowse.current = null;
          setRecent(r);
          setGroupPins(p);
          if (w) setWork(w);
        }
        setBrowseLoaded(true);
        if ("reason" in read) failLoad(read.reason, "Documents");
        else setListError(null);
      })
      .catch((reason: unknown) => {
        if (isCurrent()) failLoad(reason, "Documents");
      });
  }, [failLoad]);
  const loadTrash = useCallback(
    (focus?: { index: number; origin: Element | null }) => {
      const inputs = currentTrash.current;
      const { active, trashOffset, filter } = inputs;
      if (!active) return;
      const request = ++trashGeneration.current;
      const isCurrent = () =>
        request === trashGeneration.current && inputs === currentTrash.current;
      // A newer post-Restore read may supersede this one; only the latest read
      // can apply the list and complete that action's pending focus.
      if (focus) focusAfterRestore.current = { ...focus, request };
      else if (focusAfterRestore.current)
        focusAfterRestore.current.request = request;
      void upTo(trashOffset, (at) => documents.trash(at, filter))
        .then((items) => {
          if (!isCurrent()) return;
          appliedTrashGeneration.current = request;
          setTrash(items);
          setTrashLoaded(true);
          setListError(null);
        })
        .catch((reason: unknown) => {
          if (isCurrent()) failLoad(reason, "Trash");
        });
    },
    [failLoad],
  );
  useEffect(() => {
    if (!active || !showTrash) return;
    const readGeneration = trashGeneration;
    loadTrash();
    return () => {
      readGeneration.current++;
    };
    // `attempt` reloads after Retry.
  }, [active, showTrash, loadTrash, trashInputs, changeVersion, attempt]);
  useEffect(() => {
    const focus = focusAfterRestore.current;
    if (!active || !showTrash) {
      focusAfterRestore.current = null;
      return;
    }
    if (!focus || focus.request !== appliedTrashGeneration.current) return;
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
  }, [trash, active, showTrash]);
  useEffect(() => {
    if (!active || !sorted) return;
    let current = true;
    const read = sort === "title" ? documents.byTitle : documents.all;
    void upTo(allOffset, (at) => read(at, includeSupport, filter))
      .then((items) => {
        if (!current) return;
        setAll(items);
        setAllLoaded(true);
        setListError(null);
      })
      .catch((reason: unknown) => {
        if (current) failLoad(reason, "Documents");
      });
    return () => {
      current = false;
    };
  }, [
    active,
    sorted,
    sort,
    allOffset,
    includeSupport,
    filter,
    changeVersion,
    attempt,
    failLoad,
  ]);
  const foldOpen = active && view === "current" && !showTrash;
  const readFinished = useCallback(
    (offset: number) => documents.finished(offset, includeSupport, filter),
    [includeSupport, filter],
  );
  const readUnlinked = useCallback(
    (offset: number) => documents.unlinked(offset, includeSupport, filter),
    [includeSupport, filter],
  );
  const finished = usePagedGroup({
    open: foldOpen && (groupedByTag ? Boolean(work?.finished) : finishedOpen),
    readPage: readFinished,
    revision: changeVersion,
    loadAction: "load Finished work",
    ...(groupedByTag && work && { total: work.finished }),
  });
  const unlinked = usePagedGroup({
    open: foldOpen && (groupedByTag ? Boolean(work?.unlinked) : unlinkedOpen),
    readPage: readUnlinked,
    revision: changeVersion,
    loadAction: "load Documents with no Plan or ticket",
    ...(groupedByTag && work && { total: work.unlinked }),
  });
  const chooseFilter = (next: LibraryTagFilter | undefined) => {
    if (next === filter) return;
    refreshRequest.current++;
    trashGeneration.current++;
    focusAfterRestore.current = null;
    setFilter(next);
    setOffset(0);
    setRecentOffset(0);
    setPinOffset(0);
    setAllOffset(0);
    setTrashOffset(0);
    setWork(null);
    setRecent([]);
    setGroupPins([]);
    setAll([]);
    setTrash([]);
    setBrowseLoaded(false);
    setAllLoaded(false);
    setTrashLoaded(false);
    setListError(null);
    pendingBrowse.current = null;
    finished.resetPaging();
    unlinked.resetPaging();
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
  useEffect(() => {
    if (!active) return;
    refresh();
    // `attempt` reloads after Retry.
  }, [active, capture, refresh, browseInputs, changeVersion, attempt]);
  useEffect(() => {
    let current = true;
    if (!active || !query.trim()) return;
    const search = () => {
      void upTo(offset, (at) =>
        documents.search(query, null, at, includeSupport, filter),
      )
        .then((r) => {
          if (current) {
            setResults(r);
            setListError(null);
            setSearchKey(desiredSearchKey);
          }
        })
        .catch((reason: unknown) => {
          if (current)
            setListError({
              failure: describeFailure(reason, "search Documents"),
              kind: "load",
              retry: retryLoad,
            });
        });
    };
    search();
    return () => {
      current = false;
    };
  }, [
    active,
    query,
    filter,
    offset,
    includeSupport,
    desiredSearchKey,
    changeVersion,
    attempt,
    retryLoad,
  ]);
  const noVisible = searchKey === desiredSearchKey && results.length === 0;
  const probeKey = JSON.stringify([query, filter]);
  useEffect(() => {
    let current = true;
    if (!active || includeSupport || !noVisible) return;
    void documents
      .search(query, null, 0, true, filter)
      .then(
        (r) =>
          current && setHiddenProbe({ key: probeKey, found: r.length > 0 }),
      )
      .catch(() => current && setHiddenProbe({ key: probeKey, found: false }));
    return () => {
      current = false;
    };
  }, [active, includeSupport, noVisible, query, filter, probeKey]);
  const hiddenMatches = hiddenProbe.key === probeKey && hiddenProbe.found;
  const open = (id: string) => {
    void loadReader(id).then((opened) => {
      if (opened) void refresh();
    });
  };
  /** Runs a list action; a failure shows beside the list with Retry. */
  const listAction = (action: string, change: () => Promise<unknown>) =>
    void change().catch((reason: unknown) =>
      setListError({
        failure: describeFailure(reason, action),
        kind: "action",
        retry: () => listAction(action, change),
      }),
    );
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
        loadTrash(
          currentTrash.current.filter === filter
            ? { index, origin }
            : undefined,
        );
        void refresh();
      }),
    );
  };
  // Results always start at the top ("Titles"), wherever the list had been scrolled to.
  useLayoutEffect(() => {
    if (searching && listBody.current) listBody.current.scrollTop = 0;
  }, [searching]);
  // A word search lists title matches before Documents that match only inside.
  const titleHits = searching
    ? results.filter((doc) => matchesTitle(doc.heading, query))
    : [];
  const bodyHits = searching
    ? results.filter((doc) => !matchesTitle(doc.heading, query))
    : [];
  const ranked = [...titleHits, ...bodyHits];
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
        <Clock aria-hidden="true" />
        Recent
        <Count>{unpinned(items).length}</Count>
      </h2>
    );
  /** Everything the arrow keys visit, in order: Documents, and the headers that fold them. */
  const rovingItems: string[] = [];
  const currentRows = groups.flatMap((group) =>
    groupedByTag || groupOpen(group.key) ? group.documents : [],
  );
  const scopeRows = showTrash
    ? trash
    : searching
      ? ranked
      : view === "current"
        ? [...groupPins, ...currentRows, ...finished.rows, ...unlinked.rows]
        : [...groupPins, ...unpinned(sorted ? all : recent)];
  const tagSections = groupedByTag
    ? groupLibraryRows(
        searching && searchKey !== desiredSearchKey ? [] : scopeRows,
        (doc) => doc.id,
        tagDisplay.vocabulary?.tags.map(({ name }) => name) ?? [],
      )
    : null;
  const tagRows = tagSections?.groups.flatMap(({ key, items }) =>
    groupOpen(key)
      ? items.map((doc) => ({ doc, id: tagOccurrence(key, doc.id) }))
      : [],
  );
  const visibleRows = tagRows?.map(({ doc }) => doc) ?? scopeRows;
  if (tagSections) {
    for (const { key, items } of tagSections.groups) {
      rovingItems.push(`group:${key}`);
      if (groupOpen(key))
        rovingItems.push(...items.map((doc) => tagOccurrence(key, doc.id)));
    }
  } else if (!showTrash && !searching && view === "current") {
    rovingItems.push(...groupPins.map((doc) => doc.id));
    for (const group of groups) {
      const key = group.key;
      rovingItems.push(`group:${key}`);
      if (groupOpen(key)) rovingItems.push(...group.documents.map((d) => d.id));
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
        setListError({
          failure: describeFailure(reason, "pin the Document"),
          kind: "action",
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
            (sectionKey && searching && !matchesTitle(doc.heading, query))) &&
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
              void refresh();
              if (inTrash) loadTrash();
            }}
            onFailure={(action, retry, reason) =>
              setListError({
                failure: describeFailure(reason, action),
                kind: "action",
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
                      <Pin fill={pinned ? "currentColor" : "none"} />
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
    searching && searchKey === desiredSearchKey && results.length > 0
      ? `${results.length}${results.length >= offset + 50 ? "+" : ""}`
      : undefined;
  const countKnown = showTrash
    ? trashLoaded
    : searching
      ? searchKey === desiredSearchKey
      : view === "current"
        ? work !== null
        : sorted
          ? allLoaded
          : browseLoaded;
  const waitingList = useWaitingDelay(
    !countKnown && listError?.kind !== "load",
    showTrash
      ? "trash"
      : searching
        ? `search:${desiredSearchKey}`
        : groupedByTag
          ? "tags"
          : view === "current"
            ? "current"
            : sorted
              ? "all"
              : "recent",
  );
  const chooseSupport = (checked: boolean) => {
    setIncludeSupport(checked);
    setOffset(0);
    setRecentOffset(0);
    setAllOffset(0);
    finished.resetPaging();
    unlinked.resetPaging();
  };
  const chooseSort = (value: string) => {
    if (value !== "opened" && value !== "updated" && value !== "title") return;
    if (value === sort) return;
    setAll([]);
    setAllLoaded(false);
    setAllOffset(0);
    setPreference("documentsSort", value);
  };
  const groupHeader = (
    key: string,
    label: string,
    count: number,
    open: boolean,
  ) => (
    <GroupHeader
      label={<span className="documents-group-name">{label}</span>}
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
        {list(items, { mark: query, passages: !titles })}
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
    groupPins.length > 0 && (
      <section aria-label="Pinned">
        <h2 className="documents-group">
          <Pin aria-hidden="true" />
          Pinned
          <Count>{groupPins.length}</Count>
        </h2>
        {list(groupPins)}
        {pins.length >= pinOffset + 50 && (
          <Pager
            noun="pinned Documents"
            onMore={() => setPinOffset(pinOffset + 50)}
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
        {work === null ? (
          waitingList && (
            <EmptyState
              size="inline"
              role="status"
              description="Loading Documents…"
            />
          )
        ) : (
          currentCount + work.finished + work.unlinked === 0 && (
            <EmptyState
              icon={<FileText />}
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
          )
        )}
        {groups.map(({ key, label, documents }) => {
          const open = groupOpen(key);
          return (
            <div key={key} className="documents-group-block">
              {groupHeader(key, label, documents.length, open)}
              {open && list(documents, { grouped: key !== "instructions" })}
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
  const tagPinsMore = !showTrash && !searching && pins.length >= pinOffset + 50;
  const tagPageMore = showTrash
    ? trash.length >= trashOffset + 50
    : searching
      ? results.length >= offset + 50
      : view === "recent"
        ? sorted
          ? all.length >= allOffset + 50
          : recent.length >= recentOffset + 50
        : false;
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
  const tagSectionList = tagSections && countKnown && (
    <section
      aria-label={showTrash ? "Trash" : "Documents grouped by tag"}
      ref={showTrash ? trashList : undefined}
    >
      <p className="px-4 py-2 text-xs text-muted-foreground" role="status">
        {tagSections.total} {tagSections.total === 1 ? "Document" : "Documents"}
        {tagTotalPartial ? " shown" : ""}
      </p>
      {tagSections.total === 0 && !tagTotalPartial && (
        <EmptyState
          icon={<SearchX />}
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
            list(items, {
              sectionKey: key,
              sectionTag: tag,
              mark: query,
              inTrash: showTrash,
            })}
        </div>
      ))}
      {tagPinsMore && (
        <Pager
          noun="pinned Documents"
          onMore={() => setPinOffset(pinOffset + 50)}
        />
      )}
      {tagPageMore && (
        <Pager
          noun="Documents"
          onMore={() => {
            if (showTrash) setTrashOffset(trashOffset + 50);
            else if (searching) setOffset(offset + 50);
            else if (sorted) setAllOffset(allOffset + 50);
            else setRecentOffset(recentOffset + 50);
          }}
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
          <MoreHorizontal />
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
                      <Clock aria-hidden="true" />
                      Recently opened
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="updated">
                      <History aria-hidden="true" />
                      Recently updated
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="title">
                      <ArrowDownAZ aria-hidden="true" />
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
              <FileText aria-hidden="true" />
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
              <Trash2 aria-hidden="true" />
              Trash
              {work && <Count className="ml-auto">{work.trashed}</Count>}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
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
        onPointerEnter={() => {
          engaged.current = true;
        }}
        onPointerLeave={() => {
          engaged.current = false;
          releaseBrowse();
        }}
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget))
            releaseBrowse(event.relatedTarget);
        }}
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
            !isLibraryRowTagEscape(event.target)
          ) {
            event.preventDefault();
            event.stopPropagation();
            setSearchOpen(false);
            setQuery("");
            setOffset(0);
            restoreSearchFocus.current = true;
          }
        }}
      >
        <div className="documents-list-head" {...enter(0)}>
          <PaneHeader
            title={showTrash ? "Trash" : "Documents"}
            hideTitle={!showTrash && !searchOpen}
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
                  aria-label="Search Documents"
                  placeholder="Search Documents…"
                  value={query}
                  count={searchTotal}
                  onValueChange={(value) => {
                    setQuery(value);
                    setOffset(0);
                  }}
                />
              ) : undefined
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
                      <Search />
                    </IconButton>
                    {onCapture && (
                      <IconButton
                        label="New Document"
                        shortcut={shortcutLabel("capture")}
                        aria-keyshortcuts={ariaKeyShortcuts("capture")}
                        onClick={onCapture}
                      >
                        <Plus />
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
          >
            {!showTrash && !searchOpen && (
              <SegmentedControl
                aria-label="Documents view"
                className="auto-cols-auto"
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
            )}
          </PaneHeader>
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
        {listError && (listError.kind === "action" || countKnown) && (
          <FailureAlert
            size="compact"
            failure={listError.failure}
            onRetry={listError.retry}
          />
        )}
        <div className="documents-list-body" ref={listBody} {...enter(1)}>
          {listError?.kind === "load" && !countKnown ? (
            <FailureState
              failure={listError.failure}
              onRetry={listError.retry}
            />
          ) : groupedByTag ? (
            (tagSectionList ??
              (waitingList ? (
                <EmptyState
                  size="inline"
                  role="status"
                  description="Loading Documents…"
                />
              ) : null))
          ) : showTrash ? (
            <section ref={trashList} aria-label="Trash">
              {!trashLoaded ? (
                waitingList && (
                  <EmptyState
                    size="inline"
                    role="status"
                    description="Loading Trash…"
                  />
                )
              ) : (
                trash.length === 0 && (
                  <EmptyState
                    icon={<Trash2 />}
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
              {trash.length >= trashOffset + 50 && (
                <Pager
                  noun="Documents in Trash"
                  onMore={() => setTrashOffset(trashOffset + 50)}
                />
              )}
            </section>
          ) : searching ? (
            <section aria-label="Search results">
              {searchKey !== desiredSearchKey ? (
                waitingList && (
                  <p
                    role="status"
                    className="px-4 py-2 text-xs text-muted-foreground"
                  >
                    Searching Documents…
                  </p>
                )
              ) : results.length === 0 ? (
                <EmptyState
                  icon={<SearchX />}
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
                <>
                  <p role="status" className="sr-only">
                    {results.length === 1
                      ? "1 result"
                      : `${results.length} results`}
                    {`: ${[
                      titleHits.length > 0 && `${titleHits.length} in titles`,
                      bodyHits.length > 0 &&
                        `${bodyHits.length} inside Documents`,
                    ]
                      .filter(Boolean)
                      .join(", ")}`}
                  </p>
                  {searchGroup("Titles", titleHits, true)}
                  {searchGroup("Inside Documents", bodyHits, false)}
                </>
              )}
              {results.length >= offset + 50 && (
                <Pager noun="results" onMore={() => setOffset(offset + 50)} />
              )}
            </section>
          ) : (
            <>
              {pinnedSection}
              {view === "current" ? (
                currentWorkSection
              ) : sorted ? (
                <section aria-label="All Documents">
                  {recentHeading(all)}
                  {!allLoaded ? (
                    waitingList && (
                      <EmptyState
                        size="inline"
                        role="status"
                        description="Loading Documents…"
                      />
                    )
                  ) : (
                    all.length === 0 && (
                      <EmptyState
                        icon={<FileText />}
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
                    )
                  )}
                  {list(unpinned(all))}
                  {all.length >= allOffset + 50 && (
                    <Pager
                      noun="Documents"
                      onMore={() => setAllOffset(allOffset + 50)}
                    />
                  )}
                </section>
              ) : (
                <section aria-label="Recently opened">
                  {recentHeading(recent)}
                  {!browseLoaded ? (
                    waitingList && (
                      <EmptyState
                        size="inline"
                        role="status"
                        description="Loading Documents…"
                      />
                    )
                  ) : (
                    recent.length === 0 && (
                      <EmptyState
                        icon={<FileText />}
                        title={
                          filter
                            ? "No matching Documents"
                            : emptyCopy("documents-recent").title
                        }
                        description={
                          filter
                            ? "Change or clear a filter."
                            : emptyCopy("documents-recent").sentence
                        }
                      />
                    )
                  )}
                  {list(unpinned(recent))}
                  {recent.length >= recentOffset + 50 && (
                    <Pager
                      noun="recent Documents"
                      onMore={() => setRecentOffset(recentOffset + 50)}
                    />
                  )}
                </section>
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
                <ArrowLeft aria-hidden="true" />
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
            <EmptyState role="status" description="Opening Document…" />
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
          onOpenPlan={(id) => {
            setSelected(null);
            places?.forget("documents", DOCUMENTS_PLACE_KEY);
            onOpenPlan(id);
          }}
          onOpenTicket={(reference) => {
            setSelected(null);
            places?.forget("documents", DOCUMENTS_PLACE_KEY);
            onOpenTicket(reference);
          }}
          onClose={() => {
            const closedId = selected.id;
            setSelected(null);
            void refresh().then(() => {
              if (navigator.current?.closest("[hidden]")) return;
              const row = [
                ...(navigator.current?.querySelectorAll<HTMLButtonElement>(
                  "[data-document-row]",
                ) ?? []),
              ].find((button) => button.dataset.documentRow === closedId);
              (row ?? searchTrigger.current)?.focus();
            });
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
                          refresh();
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
      {capture && (
        <DocumentEditor
          initial={null}
          currentTicket={currentTicket}
          onClose={() => {
            onCaptureClose();
            refresh();
          }}
        />
      )}
    </div>
  );
}
