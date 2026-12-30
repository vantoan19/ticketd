import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { PlaceStore } from "@/app/navigation";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";
import { FilterChip } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import {
  LibraryTagFilterChips,
  LibraryTagFilterMenu,
} from "@/features/tags/LibraryTagControls";
import {
  groupLibraryRows,
  tagOccurrence,
} from "@/features/tags/library-tag-sections";
import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { Pager } from "@/components/ui/pager";
import { NavigatorSearch } from "@/components/ui/navigator";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  sameRowProps,
  useGroupedListFocus,
} from "@/components/ui/use-grouped-list";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import type { AttachmentPreviewCommands } from "./AttachmentPreview";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useStatusLine } from "@/components/ui/use-status-line";
import { emptyCopy } from "@/lib/empty-copy-views";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { setPreference, usePreferences } from "@/lib/preferences";
import { useVisible, useWrote, Visibility } from "@/lib/workspace-reads";
import { startOfLocalDay } from "@/lib/format";
import { useSteady } from "@/lib/steady";
import {
  attachments,
  type Attachment,
  type AttachmentSearchResult,
  type AttachmentBrowseRow,
  type AttachmentBrowseSort,
  type AttachmentBrowseType,
  type AttachmentHome,
} from "@/lib/api/attachments";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  StorageChecks,
  THUMBNAIL_AWAY,
  THUMBNAIL_HERE,
  useAvailability,
} from "@/features/sync-review/availability";
import {
  isLibraryRowTagEscape,
  useLibraryTagDisplay,
} from "@/features/tags/library-tags";
import {
  FILES_PLACE_KEY,
  freshFilesPlace,
  type FilesPlace,
} from "./files-place";
import { AttachmentCleanup } from "./AttachmentCleanup";
import { DuplicateAttachmentDialog } from "./DuplicateAttachmentDialog";
import { AttachmentContactSheet } from "./AttachmentContactSheet";
import { AttachmentPicker } from "./AttachmentPicker";
import { AttachmentLibraryMenu } from "./AttachmentLibraryMenu";
import { AttachmentPreview, AttachmentPreviewPane } from "./AttachmentPreview";
import { AttachmentListRows } from "./AttachmentListRows";
import {
  attachmentEntryAvailabilityIds,
  localAttachmentIds,
  attachmentEntryIds,
  attachmentStackIds,
  type AttachmentListEntry,
  type AttachmentStack,
} from "./attachment-list-entries";
import { useFileActions } from "./use-file-actions";
import { AttachmentRow } from "./AttachmentRow";
import { PurgeAttachment } from "./PurgeAttachment";
import { restoreQuarantinedFile } from "./preview-actions";
import { RemoveRemoteAttachment } from "./RemoveRemoteAttachment";
import { FILE_TYPE_LABELS, purged } from "./file-words";
import {
  applyAttachmentOpens,
  useAttachmentOpenTimes,
} from "./attachment-opens";
import { attachmentRecentGroups } from "./attachment-recent-groups";
import { AttachmentWorkList } from "./AttachmentWorkList";
import { FilesListLoading } from "./FilesListLoading";
import {
  useAttachmentContactSheet,
  useAttachmentHomeSet,
  useBrowseFiles,
  useFileTypeCounts,
} from "./file-reads";
import { useAttachmentWork } from "./use-attachment-work";
import { ATTACHMENT_PAGE, useAttachmentSearch } from "./use-attachment-search";
import "./attachment-library.css";

export type AttachmentCommands = {
  search: (() => void) | null;
  add: (() => void) | null;
  open: (() => void) | null;
  more: (() => void) | null;
  back: (() => void) | null;
  /** Opens a file's preview while Files is on screen. */
  show: (file: Attachment) => void;
};

type Selection = {
  anchor: string;
  stackId?: string | undefined;
  openingRow?: string | undefined;
  contactSet?:
    | {
        source: AttachmentStack["source"];
        ids?: readonly string[];
        navigatorFilters?: string;
      }
    | undefined;
} & (
  | { kind: "file"; file: Attachment; renameRequest: number }
  | { kind: "sheet"; source: AttachmentStack["source"] }
);

/** From here on, Current work is too long for names over two lines. */
const CROWDED_FILES = 100;

const EMPTY_STORAGE_CHECKS: ReadonlySet<string> = new Set();

function sameStringSet(
  a: ReadonlySet<string>,
  b: ReadonlySet<string>,
): boolean {
  if (a === b) return true;
  if (a.size !== b.size) return false;
  for (const item of a) {
    if (!b.has(item)) return false;
  }
  return true;
}

export function AttachmentLibrary({
  active = true,
  onCommandsChange,
  onOpenPlan,
  places,
}: {
  /** False while another page is shown. Files keeps its rows, and closes what was open over them. */
  active?: boolean;
  onCommandsChange?: (commands: AttachmentCommands | null) => void;
  onOpenPlan?: (id: string) => void;
  /** Where Files keeps its place for the session. */
  places?: PlaceStore;
}) {
  return (
    <div className="attachment-library-host">
      <Visibility hidden={!active}>
        <StatusLineRegion>
          <Library
            active={active}
            onCommandsChange={onCommandsChange}
            onOpenPlan={onOpenPlan}
            places={places}
          />
        </StatusLineRegion>
      </Visibility>
    </div>
  );
}

function Library({
  active,
  onCommandsChange,
  onOpenPlan,
  places,
}: {
  active: boolean;
  onCommandsChange: ((commands: AttachmentCommands | null) => void) | undefined;
  onOpenPlan: ((id: string) => void) | undefined;
  places: PlaceStore | undefined;
}) {
  const { copyLink, exportFile } = useFileActions();
  const statusLine = useStatusLine();
  const openSettings = useContext(SettingsNavigation);
  const [start] = useState(
    () => places?.recall("attachments", FILES_PLACE_KEY) ?? freshFilesPlace,
  );
  const [view, setView] = useState(start.view);
  const [search, setSearch] = useState(start.search);
  const [searching, setSearching] = useState(start.searching);
  const [sort, setSort] = useState<AttachmentBrowseSort>(start.sort);
  const [fileType, setFileType] = useState<AttachmentBrowseType>(
    start.fileType,
  );
  const [tagFilter, setTagFilter] = useState(start.tagFilter);
  const filtersKey = JSON.stringify([fileType, tagFilter]);
  const [groupedByTag, setGroupedByTag] = useState(start.groupedByTag);
  const [quarantined, setQuarantined] = useState(start.quarantined);
  const [limit, setLimit] = useState(start.limit);
  const [picker, setPicker] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [cleanup, setCleanup] = useState(false);
  const [duplicates, setDuplicates] = useState(false);
  const [purging, setPurging] = useState<Attachment | null>(null);
  const [removing, setRemoving] = useState<Attachment | null>(null);
  const [selection, setSelection] = useState<Selection | null>(
    start.open
      ? {
          kind: "file",
          file: start.open,
          anchor: start.open.id,
          ...(start.openOpeningRow && { openingRow: start.openOpeningRow }),
          ...(start.openStackId && { stackId: start.openStackId }),
          ...(start.openContactSet && { contactSet: start.openContactSet }),
          renameRequest: 0,
        }
      : null,
  );
  const chosenFile = selection?.kind === "file" ? selection : null;
  const sheet = selection?.kind === "sheet" ? selection : null;
  const selected = chosenFile?.file ?? null;
  const [walkFile, setWalkFile] = useState<Attachment | null>(null);
  const [viewer, setViewer] = useState<{
    file: Attachment;
    files: Attachment[] | null;
    opener: HTMLButtonElement;
  } | null>(null);
  function selectFile(
    file: Attachment,
    rename = false,
    from?: Pick<Selection, "openingRow" | "stackId" | "contactSet">,
  ) {
    setSelection((previous) => ({
      kind: "file",
      file,
      anchor: file.id,
      ...from,
      renameRequest:
        rename && previous?.kind === "file"
          ? previous.renameRequest + 1
          : Number(rename),
    }));
  }
  function contactSetForStack(stack: AttachmentStack) {
    return {
      source: stack.source,
      navigatorFilters: filtersKey,
      ...((tagFilter || fileType !== "all" || searching) && {
        ids: attachmentStackIds(stack),
      }),
    };
  }
  function selectStack(stack: AttachmentStack) {
    const anchor = stack.compact
      ? stack.compact.members[0]?.id
      : stack.files[0]?.attachment.id;
    if (anchor)
      setSelection({
        kind: "sheet",
        source: stack.source,
        anchor,
        stackId: stack.id,
        contactSet: contactSetForStack(stack),
      });
  }
  function openHome(home: AttachmentHome, file: Attachment) {
    setSelection({
      kind: "sheet",
      source: home,
      anchor: file.id,
      stackId: chosenFile?.stackId,
      openingRow: chosenFile?.openingRow ?? chosenFile?.anchor,
    });
  }
  const { openFiles } = usePreferences();
  const workspace = useRef<HTMLDivElement>(null);
  const [narrow, setNarrow] = useState(false);
  useLayoutEffect(() => {
    const pane = workspace.current;
    if (!pane || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const width = entry?.contentRect.width ?? 0;
      if (width > 0) setNarrow(width < 880);
    });
    observer.observe(pane);
    return () => observer.disconnect();
  }, []);
  const expanded = !narrow && openFiles === "expanded";
  const listShown = !selection || (!narrow && (!expanded || sheet !== null));
  const openedContactSet = selection?.contactSet;
  const currentSet = useAttachmentHomeSet(
    !openedContactSet && !groupedByTag ? (chosenFile?.anchor ?? null) : null,
  );
  const addTrigger = useRef<HTMLButtonElement>(null);
  const libraryActions = useRef<HTMLButtonElement>(null);
  const listPane = useRef<HTMLElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const searchTrigger = useRef<HTMLButtonElement>(null);
  const searchInput = useCallback(
    () =>
      listPane.current?.querySelector<HTMLInputElement>("input[type='search']"),
    [],
  );
  const [previewCommands, setPreviewCommands] =
    useState<AttachmentPreviewCommands | null>(null);
  const returnTo = useRef<readonly (string | undefined)[] | "search" | null>(
    null,
  );
  /** Set once Current work is read: it unfolds the group holding the row to return to. */
  const revealRow = useRef<(rows: readonly (string | undefined)[]) => void>(
    () => {},
  );
  const closePreview = useCallback(() => {
    if (!selection) return;
    revealRow.current([
      selection.openingRow,
      selection.anchor,
      selection.stackId,
    ]);
    returnTo.current =
      selection.kind === "sheet"
        ? [selection.stackId, selection.anchor, selection.openingRow]
        : [selection.openingRow, selection.anchor, selection.stackId];
    setSelection(null);
  }, [selection, setSelection]);
  useLayoutEffect(() => {
    if (selection || !returnTo.current) return;
    const target = returnTo.current;
    returnTo.current = null;
    const search = searchInput();
    if (target === "search") {
      search?.focus();
      return;
    }
    const rows = [
      ...(list.current?.querySelectorAll<HTMLButtonElement>(
        "[data-slot='attachment-row']",
      ) ?? []),
    ];
    const row = target
      .map((id) => id && rows.find((row) => row.dataset.id === id))
      .find(Boolean);
    const matchingFile = rows.find(
      (row) =>
        row.dataset.attachmentId && target.includes(row.dataset.attachmentId),
    );
    (row || matchingFile || search || searchTrigger.current)?.focus();
  }, [selection, searchInput]);
  const closeSearch = () => {
    setSearch("");
    setSearching(false);
    requestAnimationFrame(() => searchTrigger.current?.focus());
  };
  const openSearch = useCallback(() => {
    if (!listShown) {
      returnTo.current = "search";
      setSelection(null);
    } else if (searching) {
      searchInput()?.focus();
    }
    setSearching(true);
  }, [listShown, searching, searchInput, setSelection]);
  const commands = useMemo<AttachmentCommands>(
    () => ({
      search: openSearch,
      add: () => setPicker(true),
      open: previewCommands?.open ?? null,
      more: previewCommands?.more ?? null,
      back: selection ? closePreview : null,
      show: (file) =>
        setSelection({
          kind: "file",
          file,
          anchor: file.id,
          renameRequest: 0,
        }),
    }),
    [
      previewCommands,
      selection,
      closePreview,
      openSearch,
      setPicker,
      setSelection,
    ],
  );
  useEffect(() => {
    onCommandsChange?.(active ? commands : null);
    return () => onCommandsChange?.(null);
  }, [active, commands, onCommandsChange]);
  // The place is written as the person works: other pages name the open file from it.
  const scrolled = useRef(start.scroll);
  const scrollRestored = useRef(false);
  const restoringScroll = useRef(false);
  const sawRestoreScroll = useRef(false);
  const clampedRestore = useRef<number | null>(null);
  const browseQueryKey = JSON.stringify([
    fileType,
    sort,
    quarantined,
    tagFilter ?? null,
  ]);
  const restoredBrowseKey = useRef(browseQueryKey);
  const wantedBrowsePages = useRef(start.browsePages ?? 1);
  const browsePagesNow = useRef(start.browsePages ?? 1);
  const openOpeningRow = chosenFile?.openingRow;
  const openStackId = chosenFile?.stackId;
  const openContactSet = chosenFile?.contactSet;
  useEffect(() => {
    places?.remember("attachments", FILES_PLACE_KEY, {
      view,
      searching,
      search,
      open: selected,
      ...(openOpeningRow && { openOpeningRow }),
      ...(openStackId && { openStackId }),
      ...(openContactSet && { openContactSet }),
      sort,
      fileType,
      ...(tagFilter && { tagFilter }),
      groupedByTag,
      quarantined,
      limit,
      ...(browsePagesNow.current > 1 && {
        browsePages: browsePagesNow.current,
      }),
      scroll: scrolled.current,
    });
  }, [
    places,
    view,
    searching,
    search,
    selected,
    openOpeningRow,
    openStackId,
    openContactSet,
    sort,
    fileType,
    tagFilter,
    groupedByTag,
    quarantined,
    limit,
  ]);
  const [hovered, setHovered] = useState(false);
  const [listFocused, setListFocused] = useState(false);
  // Leaving keeps the list and the open file or stack (including any active rename),
  // and closes modal overlays and hover state.
  const [wasActive, setWasActive] = useState(active);
  if (active !== wasActive) {
    setWasActive(active);
    if (!active) {
      setPicker(false);
      setCleanup(false);
      setDuplicates(false);
      setPurging(null);
      setRemoving(null);
      setViewer(null);
      setWalkFile(null);
      setHovered(false);
      setListFocused(false);
    }
  }
  useEffect(() => {
    if (!active) statusLine.dismiss();
  }, [active, statusLine]);
  const wrote = useWrote();
  const retrySearch = () => setRefresh((value) => value + 1);
  const changed = () => {
    retrySearch();
    void wrote();
  };
  const showCurrent = view === "current" && !searching && !quarantined;
  const showRecent = view === "recent" && !searching && !quarantined;
  const showQuarantine = quarantined && !searching;
  const showBrowse = showRecent || showQuarantine;
  const readNavigator = listShown || groupedByTag || Boolean(openedContactSet);
  const holdLiveChanges = !tagFilter && listShown && (hovered || listFocused);
  const {
    files: searchFiles,
    matches,
    loading,
    pending,
    error,
    answered,
    more,
    known,
  } = useAttachmentSearch(
    search,
    quarantined ? "quarantined" : "all",
    null,
    limit,
    refresh,
    holdLiveChanges,
    active && searching && readNavigator,
    true,
    fileType,
    tagFilter,
  );
  const openedHere = useAttachmentOpenTimes();
  const files = applyAttachmentOpens(searchFiles, openedHere);
  const current = useAttachmentWork(
    showCurrent && readNavigator,
    holdLiveChanges,
    openedHere,
    fileType,
    tagFilter,
    groupedByTag,
    Boolean(openedContactSet || sheet),
  );
  useLayoutEffect(() => {
    revealRow.current = current.reveal;
  });
  const browse = useBrowseFiles(
    { fileType, sort, quarantined, tagFilter },
    showBrowse && readNavigator,
    holdLiveChanges,
  );
  const relatedCounts = showCurrent ? current.work?.counts : browse.counts;
  const countsAreCurrent = showCurrent ? current.isCurrent : browse.current;
  const latestCounts =
    !searching && countsAreCurrent && relatedCounts && "Ok" in relatedCounts
      ? relatedCounts.Ok
      : undefined;
  const countRead = useFileTypeCounts(
    quarantined,
    searching && readNavigator,
    holdLiveChanges,
    tagFilter,
    latestCounts,
  );
  const counts = latestCounts ?? countRead.value ?? null;
  const countFailure = searching
    ? countRead.failure
    : relatedCounts && "Err" in relatedCounts
      ? describeFailure(relatedCounts.Err, "load file type counts")
      : null;
  const retryCounts = searching
    ? countRead.retry
    : showCurrent
      ? current.retry
      : browse.refresh;
  // Remember how many browse pages are loaded, and reload them on return if
  // the shared read cache evicted earlier pages before scroll restores.
  useEffect(() => {
    if (!showBrowse || !browse.loaded) return;
    if (browseQueryKey !== restoredBrowseKey.current) {
      wantedBrowsePages.current = 1;
      restoredBrowseKey.current = browseQueryKey;
    }
    const loadedPages = Math.max(
      1,
      Math.ceil(browse.rows.length / ATTACHMENT_PAGE),
    );
    if (loadedPages < wantedBrowsePages.current && browse.more > 0) {
      if (!browse.loadingMore && !browse.failure) browse.showMore();
      return;
    }
    if (loadedPages >= wantedBrowsePages.current || browse.more === 0)
      wantedBrowsePages.current = 1;
    browsePagesNow.current = loadedPages;
    const place = places?.recall("attachments", FILES_PLACE_KEY);
    if (place && (place.browsePages ?? 1) !== loadedPages) {
      const rest: FilesPlace = { ...place };
      if (loadedPages > 1) rest.browsePages = loadedPages;
      else delete rest.browsePages;
      places?.remember("attachments", FILES_PLACE_KEY, rest);
    }
  }, [showBrowse, browse, browseQueryKey, places]);
  // Visits are device-local. Refresh only the active sort that uses them,
  // after the user leaves the list so an open file cannot jump under the pointer.
  const openOrder = useRef(new Map<string, ReadonlyMap<string, string>>());
  const filesVisible = useVisible();
  const browseScope = JSON.stringify([quarantined, fileType, tagFilter]);
  const refreshBrowse = browse.refresh;
  useEffect(() => {
    if (
      !filesVisible ||
      !listShown ||
      holdLiveChanges ||
      !showBrowse ||
      sort !== "opened" ||
      !browse.loaded ||
      !openedHere.size ||
      openOrder.current.get(browseScope) === openedHere
    )
      return;
    openOrder.current.set(browseScope, openedHere);
    refreshBrowse();
  }, [
    filesVisible,
    listShown,
    holdLiveChanges,
    showBrowse,
    sort,
    browse.loaded,
    browseScope,
    openedHere,
    refreshBrowse,
  ]);
  const browseFiles = useMemo(
    () => applyAttachmentOpens(browse.rows, openedHere),
    [browse.rows, openedHere],
  );
  // Rows say "Today" and "14:05": they are drawn again when the day changes.
  const today = startOfLocalDay(new Date());
  const grouped = showRecent && sort === "added";
  const recentGroups = useMemo(
    () => (grouped ? attachmentRecentGroups(browseFiles, today) : []),
    [grouped, browseFiles, today],
  );
  const searchFolds = current.folds;
  const searchNames = useMemo(
    () => (matches ? applyAttachmentOpens(matches.names, openedHere) : []),
    [matches, openedHere],
  );
  const searchEntries = useMemo(
    () =>
      matches?.homes.map(({ source, files }) => ({
        id: `stack:search:${source.kind}:${source.id}`,
        source,
        files: applyAttachmentOpens(files, openedHere),
      })) ?? [],
    [matches, openedHere],
  );
  const { flattenedSearchStacks, searchWorkEntries } = useMemo(() => {
    const flattened = new Map<string, AttachmentStack>();
    const entries = searchEntries.flatMap<AttachmentListEntry>((entry) => {
      if ((!tagFilter && fileType === "all") || entry.files.length >= 4)
        return [entry];
      for (const { attachment } of entry.files)
        flattened.set(attachment.id, entry);
      return [...entry.files];
    });
    return { flattenedSearchStacks: flattened, searchWorkEntries: entries };
  }, [searchEntries, tagFilter, fileType]);
  const searchTotal = matches
    ? matches.names_count + matches.work_count
    : undefined;
  const hasSearchFiles = Boolean(searchTotal);
  const navigatorEntries: readonly AttachmentListEntry[] = showCurrent
    ? [
        ...current.groups.flatMap(({ entries }) => entries),
        ...current.finishedEntries,
      ]
    : showRecent
      ? recentGroups.flatMap(({ entries }) => entries)
      : searching
        ? searchEntries
        : [];
  const navigatorFiltersChanged =
    openedContactSet?.navigatorFilters !== undefined &&
    openedContactSet.navigatorFilters !== filtersKey;
  // Read the same members the current navigator stack is showing. A set
  // opened through Home has no navigator origin and keeps its full order.
  const followsStack =
    openedContactSet?.navigatorFilters !== undefined &&
    (navigatorFiltersChanged || openedContactSet.ids !== undefined);
  const currentStack = followsStack
    ? navigatorEntries.find(
        (entry): entry is AttachmentStack =>
          "id" in entry && entry.id === selection?.stackId,
      )
    : undefined;
  const missingStack = followsStack && !currentStack;
  const contactSet =
    currentStack && openedContactSet
      ? {
          ...openedContactSet,
          ids: attachmentStackIds(currentStack),
        }
      : openedContactSet;
  const sheetSet = useAttachmentContactSheet(
    missingStack ? null : (sheet?.source ?? contactSet?.source ?? null),
    contactSet?.ids,
  );
  const loadingStack = showCurrent
    ? (!current.work && !current.failure) ||
      (current.finished.open &&
        !current.finished.loaded &&
        !current.finished.failure)
    : showBrowse
      ? !browse.loaded && !browse.failure
      : !known && !error;
  const sheetRows = missingStack
    ? loadingStack
      ? undefined
      : []
    : sheetSet.value;
  const sheetHome = sheetRows?.[0]?.home;
  const walkFileExcluded =
    walkFile &&
    sheetRows &&
    !sheetRows.some(({ attachment }) => attachment.id === walkFile.id);
  if (walkFile && (!sheet || walkFileExcluded)) setWalkFile(null);
  function selectSheetTile(file: Attachment) {
    if (!sheet) return;
    const stack = navigatorEntries.find(
      (entry): entry is AttachmentStack =>
        "id" in entry && attachmentStackIds(entry).includes(file.id),
    );
    const stackId = stack?.id ?? sheet.stackId;
    if (stackId) current.folds.setOpen(stackId, true);
    selectFile(file, false, {
      openingRow: sheet.openingRow,
      stackId: sheet.stackId ?? stackId,
      contactSet: contactSet ?? { source: sheet.source },
    });
  }
  const hasCurrentFiles = Boolean(
    current.work &&
    current.work.current + current.finishedCount + current.unusedCount > 0,
  );
  const libraryEmpty =
    fileType === "all" &&
    !tagFilter &&
    !quarantined &&
    (showCurrent
      ? current.work !== null && !hasCurrentFiles
      : showRecent
        ? browse.loaded && !browse.failure && browseFiles.length === 0
        : !loading &&
          !error &&
          !hasSearchFiles &&
          files.length === 0 &&
          answered.search.trim() === "");
  const visibleFiles = useMemo<
    (AttachmentSearchResult | AttachmentBrowseRow)[]
  >(
    () =>
      showCurrent
        ? groupedByTag
          ? [
              ...current.groups.flatMap(({ files }) => files),
              ...current.finished.rows,
              ...current.unused.rows,
            ]
          : current.visibleFiles
        : showBrowse
          ? browseFiles
          : matches
            ? [...searchNames, ...searchEntries.flatMap((entry) => entry.files)]
            : files,
    [
      showCurrent,
      groupedByTag,
      current.groups,
      current.finished.rows,
      current.unused.rows,
      current.visibleFiles,
      showBrowse,
      browseFiles,
      matches,
      searchNames,
      searchEntries,
      files,
    ],
  );
  const tagDisplay = useLibraryTagDisplay(
    "files",
    readNavigator &&
      (groupedByTag ||
        Boolean(tagFilter) ||
        visibleFiles.some((row) => Boolean(row.tags?.length)) ||
        (showCurrent &&
          current.groups.some(
            ({ open, stacks }) =>
              open && stacks.some(({ has_tags }) => has_tags),
          ))),
  );
  const tagVocabulary = tagDisplay.vocabulary?.tags;
  const tagSections = useMemo(
    () =>
      groupedByTag
        ? groupLibraryRows(
            visibleFiles,
            (row) => row.attachment.id,
            tagVocabulary?.map(({ name }) => name) ?? [],
          )
        : null,
    [groupedByTag, visibleFiles, tagVocabulary],
  );
  const tagOccurrences = useMemo(
    () =>
      tagSections?.groups.flatMap(({ key, items }) =>
        current.folds.isOpen(key)
          ? items.map((row) => ({
              row,
              id: tagOccurrence(key, row.attachment.id),
            }))
          : [],
      ),
    [tagSections, current.folds],
  );
  const previewSet = contactSet
    ? sheetRows
    : tagOccurrences
      ? [
          ...new Map(
            tagOccurrences.map(({ row }) => [row.attachment.id, row]),
          ).values(),
        ]
      : currentSet.value;
  const setMember = previewSet?.find(
    ({ attachment }) => attachment.id === selected?.id,
  );
  function browseFilesFor(file: Attachment) {
    return setMember && previewSet
      ? previewSet.map(({ attachment }) =>
          attachment.id === file.id ? file : attachment,
        )
      : [file];
  }
  // The modal opens immediately. Capture its independent browse set once a
  // pending home read resolves for the file that opened it.
  if (viewer && !viewer.files && previewSet && selected?.id === viewer.file.id)
    setViewer({ ...viewer, files: browseFilesFor(viewer.file) });
  const availabilityIds = useMemo(() => {
    if (tagOccurrences) {
      return localAttachmentIds(tagOccurrences.map(({ row }) => row));
    }
    if (showCurrent) {
      return attachmentEntryAvailabilityIds(
        [
          ...current.groups.flatMap(({ open, shown }) => (open ? shown : [])),
          ...(current.finished.open ? current.finishedEntries : []),
          ...(current.unused.open ? current.unused.rows : []),
        ],
        current.folds.isOpen,
      );
    }
    if (showRecent && sort === "added") {
      return attachmentEntryAvailabilityIds(
        recentGroups.flatMap(({ entries }) => entries),
        current.folds.isOpen,
      );
    }
    if (searching && matches) {
      return attachmentEntryAvailabilityIds(
        [...searchNames, ...searchWorkEntries],
        searchFolds.isOpen,
      );
    }
    return localAttachmentIds(visibleFiles);
  }, [
    tagOccurrences,
    showCurrent,
    current.groups,
    current.finished.open,
    current.finishedEntries,
    current.unused.open,
    current.unused.rows,
    current.folds,
    showRecent,
    sort,
    recentGroups,
    searching,
    matches,
    searchNames,
    searchWorkEntries,
    searchFolds,
    visibleFiles,
  ]);
  const availability = useAvailability(availabilityIds, listShown);
  const thumbnailStorage = (id: string) =>
    availability.hereFor(id) ? THUMBNAIL_HERE : THUMBNAIL_AWAY;
  const rawStorageChecks = useMemo<ReadonlySet<string>>(() => {
    const pending = availabilityIds.filter(
      (id) => !availability.currentFor(id),
    );
    return pending.length === 0 ? EMPTY_STORAGE_CHECKS : new Set(pending);
  }, [availabilityIds, availability]);
  const [stableStorageChecks, setStableStorageChecks] =
    useState<ReadonlySet<string>>(EMPTY_STORAGE_CHECKS);
  const storageChecks = sameStringSet(stableStorageChecks, rawStorageChecks)
    ? stableStorageChecks
    : rawStorageChecks;
  if (storageChecks !== stableStorageChecks) {
    setStableStorageChecks(storageChecks);
  }
  const storageFailure = availability.failedRead();
  const visibleIds = useMemo(
    () =>
      tagSections
        ? tagSections.groups.flatMap(({ key, items }) => [
            `group:${key}`,
            ...(current.folds.isOpen(key)
              ? items.map(({ attachment }) => tagOccurrence(key, attachment.id))
              : []),
          ])
        : showCurrent
          ? current.visibleIds
          : showRecent && sort === "added"
            ? recentGroups.flatMap(({ entries }) =>
                attachmentEntryIds(entries, current.folds.isOpen),
              )
            : searching && matches
              ? attachmentEntryIds(
                  [...searchNames, ...searchWorkEntries],
                  searchFolds.isOpen,
                )
              : visibleFiles.map(({ attachment }) => attachment.id),
    [
      tagSections,
      current.folds,
      current.visibleIds,
      showCurrent,
      showRecent,
      sort,
      recentGroups,
      searching,
      matches,
      searchNames,
      searchWorkEntries,
      searchFolds,
      visibleFiles,
    ],
  );
  const selectedRow = selected?.id;
  const stackFallback =
    chosenFile?.stackId ??
    sheet?.stackId ??
    (selectedRow && !visibleIds.includes(selectedRow)
      ? navigatorEntries.find(
          (entry): entry is AttachmentStack =>
            "id" in entry && attachmentStackIds(entry).includes(selectedRow),
        )?.id
      : undefined);
  const roving = useGroupedListFocus(
    list,
    visibleIds,
    "attachments-move",
    tagOccurrences
      ? tagOccurrences.find(({ row }) => row.attachment.id === selected?.id)?.id
      : selectedRow && visibleIds.includes(selectedRow)
        ? selectedRow
        : stackFallback,
  );
  function restore(file: Attachment) {
    void restoreQuarantinedFile(file, changed)
      .then((outcome) => statusLine.show(outcome))
      .catch((reason: unknown) => {
        const failure = describeFailure(reason, `restore ${file.display_name}`);
        statusLine.show({
          tone: "error",
          message: `${failure.title}. ${failure.sentence}`,
          details: failure.details,
          ...(failure.action === "retry" && {
            action: { label: "Retry", run: () => restore(file) },
          }),
        });
      });
  }
  function download(file: Attachment) {
    availability.download(file.id).catch((reason: unknown) => {
      const failure = describeFailure(reason, `download ${file.display_name}`);
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: () => download(file) },
        }),
      });
    });
  }
  /** What a row can ask for. Steady, so a row skips a redraw that changes nothing on it. */
  const act = useSteady(
    (
      action: RowAction,
      file: Attachment,
      stack?: AttachmentStack,
      occurrenceId?: string,
    ) => {
      const from = stack
        ? { stackId: stack.id, contactSet: contactSetForStack(stack) }
        : occurrenceId
          ? { openingRow: occurrenceId }
          : undefined;
      if (action === "open") selectFile(file, false, from);
      else if (action === "rename") selectFile(file, true, from);
      else if (action === "download") download(file);
      else if (action === "restore") restore(file);
      else if (action === "copyLink") copyLink(file);
      else if (action === "export") exportFile(file);
      else if (action === "removeRemote") setRemoving(file);
      else setPurging(file);
    },
  );
  /** The library's own actions on a file, for its row menu and the preview's "…". */
  function fileActions(file: Attachment, inPreview: boolean) {
    const quarantined =
      Boolean(file.quarantined) && file.purge_state !== "purged";
    const canDownload =
      !inPreview && availability.of(file.id)?.state === "not_downloaded";
    const canRestore = !inPreview && quarantined && !purged(file);
    const canRemoveRemote = file.kind === "external_reference";
    const hasDestructive = canRemoveRemote || quarantined;
    if (!canDownload && !canRestore && !hasDestructive) return null;
    return (
      <>
        {canDownload && (
          <DropdownMenuItem onSelect={() => download(file)}>
            <DesktopIcon name="CloudDownload" />
            Download
          </DropdownMenuItem>
        )}
        {canRestore && (
          <DropdownMenuItem onSelect={() => restore(file)}>
            <DesktopIcon name="RotateCcw" />
            Restore
          </DropdownMenuItem>
        )}
        {hasDestructive && (
          <>
            {!inPreview && <DropdownMenuSeparator />}
            {canRemoveRemote && (
              <DropdownMenuItem
                variant="destructive"
                onSelect={() => setRemoving(file)}
              >
                <DesktopIcon name="Unlink" />
                Remove from ticketd…
              </DropdownMenuItem>
            )}
            {quarantined && (
              <DropdownMenuItem
                variant="destructive"
                onSelect={() => setPurging(file)}
              >
                <DesktopIcon name="Trash2" />
                {file.purge_state === "pending"
                  ? "Finish deleting…"
                  : "Delete permanently…"}
              </DropdownMenuItem>
            )}
          </>
        )}
      </>
    );
  }
  const query = answered.search.trim();
  const chooseType = (next: AttachmentBrowseType) => {
    setFileType(next);
    setLimit(ATTACHMENT_PAGE);
  };
  const chooseTagFilter = (next: LibraryTagFilter | undefined) => {
    setTagFilter(next);
    setLimit(ATTACHMENT_PAGE);
  };
  const leaveQuarantine = () => {
    if (searching) closeSearch();
    setQuarantined(false);
    if (selected?.quarantined) setSelection(null);
    requestAnimationFrame(() => searchTrigger.current?.focus());
  };
  const header = (
    <PaneHeader
      title={quarantined ? "Quarantine" : "Files"}
      hideTitle={false}
      leading={
        quarantined ? (
          <ReturnCrumb
            origin="Files"
            arrowSize={16}
            onReturn={leaveQuarantine}
          />
        ) : undefined
      }
      titleEditor={
        searching ? (
          <NavigatorSearch
            clearIconSize={16}
            aria-label="Search files"
            placeholder="Search files…"
            value={search}
            count={searchTotal}
            onValueChange={(value) => {
              setSearch(value);
              setLimit(ATTACHMENT_PAGE);
            }}
          />
        ) : undefined
      }
      actions={
        <>
          {!searching && (
            <IconButton
              ref={searchTrigger}
              size="icon-compact"
              label="Search files"
              shortcut={shortcutLabel("attachments-search")}
              aria-keyshortcuts={ariaKeyShortcuts("attachments-search")}
              onClick={openSearch}
            >
              <DesktopIcon name="Search" />
            </IconButton>
          )}
          {(!libraryEmpty || searching) && (
            <LibraryTagFilterMenu
              collection="files"
              filter={tagFilter}
              onChange={chooseTagFilter}
              fileTypes={{
                options: Object.entries(FILE_TYPE_LABELS).map(
                  ([value, label]) => ({
                    value,
                    label,
                    icon: <DesktopIcon name="File" />,
                  }),
                ),
                selected: fileType,
                onSelect: (value) => {
                  const next = (
                    Object.keys(FILE_TYPE_LABELS) as AttachmentBrowseType[]
                  ).find((type) => type === value);
                  if (next) chooseType(next);
                },
                onClear: () => chooseType("all"),
              }}
            />
          )}
          {(!libraryEmpty ||
            searching ||
            openSettings ||
            Boolean(counts?.quarantined)) && (
            <AttachmentLibraryMenu
              grouping={{
                grouped: groupedByTag,
                onChange: (next) => {
                  setGroupedByTag(next);
                  if (next && sheet?.contactSet) closePreview();
                },
                defaultLabel: showCurrent
                  ? "Group by Plan"
                  : showRecent && sort === "added"
                    ? "Group by date"
                    : "Default grouping",
              }}
              displayOnly={searching}
              sort={sort}
              fileType={fileType}
              counts={counts}
              unusedCount={fileType === "all" ? current.unusedTotal : undefined}
              onSort={(order) => {
                setSort(order);
                if (!quarantined) setView("recent");
              }}
              onType={chooseType}
              onCleanup={libraryEmpty ? undefined : () => setCleanup(true)}
              onFindDuplicates={
                libraryEmpty || searching || quarantined
                  ? undefined
                  : () => setDuplicates(true)
              }
              triggerRef={libraryActions}
              onQuarantine={() => setQuarantined(true)}
              onSettings={
                openSettings ? () => openSettings("files") : undefined
              }
            />
          )}
          {!searching && (
            <IconButton
              size="icon-compact"
              label="Add files"
              shortcut={shortcutLabel("attachments-add")}
              ref={addTrigger}
              aria-keyshortcuts={ariaKeyShortcuts("attachments-add")}
              onClick={() => setPicker(true)}
            >
              <DesktopIcon name="Plus" />
            </IconButton>
          )}
        </>
      }
    />
  );
  // A library this full reads as a list: names give way rather than rows growing.
  const crowded = (current.work?.current ?? 0) >= CROWDED_FILES;
  const viewTabs = !searching && !quarantined && (
    <div className="attachment-view-bar">
      <SegmentedControl
        aria-label="Files view"
        value={view}
        onValueChange={setView}
        options={[
          {
            value: "current",
            label: "Current work",
            ...(current.work ? { count: current.work.current } : {}),
          },
          { value: "recent", label: "Recent" },
        ]}
      />
    </div>
  );
  const renderRow = (
    row: AttachmentSearchResult | AttachmentBrowseRow,
    homeInSet = false,
    stack?: AttachmentStack,
    section?: { key: string; tag?: string | undefined },
  ) => {
    const file = row.attachment;
    const occurrenceId = section && tagOccurrence(section.key, file.id);
    return (
      <LibraryRow
        key={occurrenceId ?? file.id}
        row={row}
        stack={stack}
        today={today}
        tagsFor={tagDisplay.tagsFor}
        {...(section?.tag && { sectionTag: section.tag })}
        {...(occurrenceId && { occurrenceId })}
        homeInSet={homeInSet}
        availability={availability.of(file.id)}
        availabilityKnown={
          availability.knownFor(file.id) && !availability.omittedFor(file.id)
        }
        thumbnailStorage={thumbnailStorage(file.id)}
        open={selected?.id === file.id}
        crowded={crowded}
        roving={roving.item(occurrenceId ?? file.id)}
        act={act}
        query={searching ? query : ""}
      />
    );
  };
  const empty = (
    <EmptyState
      icon={<DesktopIcon name="Paperclip" size="inherit" />}
      title={emptyCopy("attachments").title}
      description={emptyCopy("attachments").sentence}
    />
  );
  const quarantineCopy = emptyCopy("attachments-quarantine");
  const emptyQuarantine = (
    <EmptyState
      icon={<DesktopIcon name="Archive" size="inherit" />}
      title={quarantineCopy.title}
      description={quarantineCopy.sentence}
    />
  );
  const emptyFiltered = (
    <EmptyState
      icon={<DesktopIcon name="SearchX" size="inherit" />}
      title="No matching files"
      description="Change or clear a filter."
    />
  );
  const emptyType = (
    <EmptyState
      icon={<DesktopIcon name="SearchX" size="inherit" />}
      title="No files of this type"
      action={
        <Button variant="outline" size="sm" onClick={() => chooseType("all")}>
          Show all types
        </Button>
      }
    />
  );
  const loadingFiles = <FilesListLoading />;
  const filePage = showBrowse ? browse : null;
  const browsePager = filePage && (
    <Pager
      more={filePage.more}
      noun="files"
      loading={filePage.loadingMore}
      onMore={filePage.showMore}
    />
  );
  let body;
  if (showCurrent) {
    if (current.failure && !current.work)
      body = <FailureState failure={current.failure} onRetry={current.retry} />;
    else if (!current.work) body = loadingFiles;
    else if (libraryEmpty) body = empty;
    else if (!hasCurrentFiles) body = tagFilter ? emptyFiltered : emptyType;
    else
      body = (
        <AttachmentWorkList
          view={current}
          item={roving.item}
          renderRows={(entries, label) => (
            <AttachmentListRows
              entries={entries}
              folds={current.folds}
              label={label}
              item={roving.item}
              renderRow={renderRow}
              thumbnailStorage={thumbnailStorage}
              onSelectStack={selectStack}
              selectedStackId={sheet?.stackId}
              openedHere={openedHere}
              defer={holdLiveChanges}
              onStackSettled={restoreListScroll}
              onStackMembers={current.onStackMembers}
            />
          )}
          onCleanup={() => setCleanup(true)}
          whole={start.scroll > 0}
          onWhole={restoreListScroll}
        />
      );
  } else if (showRecent) {
    if (browse.failure && !browse.loaded)
      body = <FailureState failure={browse.failure} onRetry={browse.retry} />;
    else if (!browse.loaded) body = loadingFiles;
    else if (libraryEmpty) body = empty;
    else if (!browseFiles.length) body = tagFilter ? emptyFiltered : emptyType;
    else
      body = (
        <>
          {recentGroups.map(({ id, label, count, entries }) => (
            <section key={id}>
              <h2 className="attachment-list-heading">
                {label} <Count>{count}</Count>
              </h2>
              <AttachmentListRows
                entries={entries}
                folds={current.folds}
                label={label}
                item={roving.item}
                renderRow={renderRow}
                thumbnailStorage={thumbnailStorage}
                onSelectStack={selectStack}
                selectedStackId={sheet?.stackId}
              />
            </section>
          ))}
          {sort !== "added" && (
            <ul className="attachment-rows" aria-label="Files">
              {browseFiles.map((row) => renderRow(row))}
            </ul>
          )}
          {browsePager}
        </>
      );
  } else if (showQuarantine) {
    if (browse.failure && !browse.loaded)
      body = <FailureState failure={browse.failure} onRetry={browse.retry} />;
    else if (!browse.loaded) body = loadingFiles;
    else if (!browseFiles.length)
      body = tagFilter
        ? emptyFiltered
        : fileType === "all"
          ? emptyQuarantine
          : emptyType;
    else
      body = (
        <>
          <ul className="attachment-rows" aria-label="Quarantined files">
            {browseFiles.map((row) => renderRow(row))}
          </ul>
          {browsePager}
        </>
      );
  } else if (error && !known)
    body = <FailureState failure={error} onRetry={retrySearch} />;
  else if (loading) body = loadingFiles;
  else if (libraryEmpty) body = empty;
  else if (!files.length && !hasSearchFiles) {
    if (query)
      body = (
        <NoSearchResults
          search={query}
          fileType={fileType}
          onClearSearch={closeSearch}
        />
      );
    else if (tagFilter) body = emptyFiltered;
    else if (quarantined && fileType === "all") body = emptyQuarantine;
    else body = emptyType;
  } else
    body = (
      <>
        {matches ? (
          <div aria-busy={pending}>
            {matches.names_count > 0 && (
              <section aria-label="Names" className="attachment-search-section">
                <h2 className="attachment-list-heading">
                  Names <Count>{matches.names_count}</Count>
                </h2>
                <AttachmentListRows
                  entries={searchNames}
                  folds={searchFolds}
                  label="Name matches"
                  item={roving.item}
                  renderRow={renderRow}
                  thumbnailStorage={thumbnailStorage}
                />
              </section>
            )}
            {matches.work_count > 0 && (
              <section
                aria-label="In tickets and Plans"
                className="attachment-search-section"
              >
                <h2 className="attachment-list-heading">
                  In tickets and Plans <Count>{matches.work_count}</Count>
                </h2>
                <AttachmentListRows
                  entries={searchWorkEntries}
                  folds={searchFolds}
                  label="Matching work"
                  item={roving.item}
                  renderRow={(row, homeInSet, stack) =>
                    renderRow(
                      row,
                      homeInSet,
                      stack ?? flattenedSearchStacks.get(row.attachment.id),
                    )
                  }
                  thumbnailStorage={thumbnailStorage}
                  onSelectStack={selectStack}
                  selectedStackId={sheet?.stackId}
                  query={query}
                />
              </section>
            )}
          </div>
        ) : (
          <ul
            className="attachment-rows"
            aria-label={quarantined ? "Quarantined files" : "Files"}
            aria-busy={pending}
          >
            {files.map((row) => renderRow(row))}
          </ul>
        )}
        {more && (
          <Pager
            more={ATTACHMENT_PAGE}
            noun="files"
            loading={pending}
            onMore={() => setLimit((value) => value + ATTACHMENT_PAGE)}
          />
        )}
      </>
    );
  const scopeKnown = showCurrent
    ? current.work !== null
    : showBrowse
      ? browse.loaded
      : known;
  // The list scrolls back once, when its rows can reach the saved offset: the
  // browser clamps a higher one, and the clamped position would then be saved
  // over it. Until then (or the last page is in) the saved offset stays.
  const moreRows = showCurrent ? false : showBrowse ? browse.more > 0 : more;
  function restoreListScroll() {
    const scroller = list.current;
    if (scrollRestored.current || !listShown || !scopeKnown || !scroller)
      return;
    const max = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
    const waitingForRows = scroller.querySelector("[data-loading-file-rows]");
    if ((moreRows || waitingForRows) && max < scrolled.current) return;
    scrollRestored.current = true;
    const target = scrolled.current;
    restoringScroll.current = true;
    sawRestoreScroll.current = false;
    scroller.scrollTop = target;
    restoringScroll.current = false;
    // In real browsers the programmatic scroll event fires asynchronously;
    // if the browser clamped the offset, ignore that one event so the saved
    // offset is not overwritten.
    clampedRestore.current =
      !sawRestoreScroll.current && scroller.scrollTop !== target
        ? scroller.scrollTop
        : null;
  }
  useLayoutEffect(() => {
    if (!active) return;
    // Not every engine keeps the place of a list while it is hidden.
    scrollRestored.current = false;
    // An open search has the focus, on every visit.
    searchInput()?.focus();
  }, [active, searchInput]);
  useLayoutEffect(restoreListScroll);
  const resultCount =
    showCurrent && current.work
      ? current.work.current + current.finishedCount + current.unusedCount
      : showBrowse
        ? latestCounts?.[fileType]
        : searchTotal;
  if (tagSections && scopeKnown) {
    const total = resultCount ?? tagSections.total;
    const partial =
      resultCount === undefined && (showBrowse ? browse.more > 0 : more);
    body = (
      <section aria-label="Files grouped by tag">
        <div
          className="attachment-chip-row text-xs text-muted-foreground"
          role="status"
        >
          {total} {total === 1 ? "file" : "files"}
          {partial ? " shown" : ""}
        </div>
        {total === 0 && emptyFiltered}
        {tagSections.groups.map((section) => {
          const open = current.folds.isOpen(section.key);
          return (
            <div key={section.key}>
              <GroupHeader
                label={section.label}
                count={section.items.length}
                open={open}
                onOpenChange={(next) =>
                  current.folds.setOpen(section.key, next)
                }
                roving={roving.item(`group:${section.key}`)}
              />
              {open && (
                <ul className="attachment-rows" aria-label={section.label}>
                  {section.items.map((row) =>
                    renderRow(row, false, undefined, section),
                  )}
                </ul>
              )}
            </div>
          );
        })}
        {browsePager}
        {showCurrent && (
          <>
            <PagedGroupBody
              page={current.finished}
              noun="finished files"
              loading={loadingFiles}
            >
              {() => null}
            </PagedGroupBody>
            <PagedGroupBody
              page={current.unused}
              noun="unused files"
              loading={loadingFiles}
            >
              {() => null}
            </PagedGroupBody>
          </>
        )}
        {searching && more && (
          <Pager
            more={ATTACHMENT_PAGE}
            noun="files"
            loading={pending}
            onMore={() => setLimit((value) => value + ATTACHMENT_PAGE)}
          />
        )}
      </section>
    );
  }
  const staleFailure = showCurrent
    ? current.work && current.failure
    : filePage
      ? filePage.loaded && filePage.failure
      : known && error;
  const retryStale = showCurrent
    ? current.retry
    : (filePage?.retry ?? retrySearch);
  return (
    <div
      className="attachment-workspace"
      ref={workspace}
      data-narrow={narrow || undefined}
      data-empty={libraryEmpty ? "" : undefined}
      onKeyDownCapture={(event) => {
        if (
          event.key === "Escape" &&
          !isLibraryRowTagEscape(event.target) &&
          searching &&
          listShown &&
          !(
            event.target instanceof HTMLElement &&
            (event.target.closest("[role='dialog'], [role='menu']") ||
              event.target
                .closest(".attachment-preview")
                ?.querySelector(".attachment-report-find"))
          )
        ) {
          event.preventDefault();
          event.stopPropagation();
          closeSearch();
        }
      }}
      onKeyDown={(event) => {
        if (
          event.defaultPrevented ||
          (event.key === "Escape" && isLibraryRowTagEscape(event.target))
        )
          return;
        if (
          event.target instanceof HTMLElement &&
          event.target.closest("[role='dialog'], [role='menu']")
        )
          return;
        if (event.key === "Escape" && searching && listShown) {
          event.preventDefault();
          event.stopPropagation();
          closeSearch();
          return;
        }
        if (
          event.target instanceof HTMLElement &&
          event.target.closest("input, textarea, [contenteditable]")
        )
          return;
        if (matchesShortcut(event, "attachments-search")) {
          event.preventDefault();
          event.stopPropagation();
          openSearch();
        } else if (matchesShortcut(event, "attachments-add")) {
          event.preventDefault();
          setPicker(true);
        } else if (event.key === "Escape" && selection) {
          event.preventDefault();
          event.stopPropagation();
          closePreview();
        } else if (event.key === "Escape" && quarantined) {
          event.preventDefault();
          event.stopPropagation();
          leaveQuarantine();
        }
      }}
    >
      <section
        ref={listPane}
        className="attachment-list-pane"
        data-crowded={crowded || undefined}
        aria-label="Files"
        tabIndex={-1}
        hidden={!listShown}
        onPointerEnter={() => setHovered(true)}
        onPointerLeave={() => setHovered(false)}
        onFocusCapture={() => setListFocused(true)}
        onBlurCapture={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget))
            setListFocused(false);
        }}
      >
        {header}
        {viewTabs}
        {(fileType !== "all" || tagFilter) && (
          <div
            className="attachment-chip-row flex-wrap"
            aria-label="Applied filters"
          >
            {fileType !== "all" && (
              <FilterChip
                dimension="Type"
                value={FILE_TYPE_LABELS[fileType]}
                removeLabel={`Remove filter ${FILE_TYPE_LABELS[fileType]}`}
                onRemove={() => chooseType("all")}
              />
            )}
            {tagFilter && (
              <LibraryTagFilterChips
                filter={tagFilter}
                vocabulary={tagDisplay.vocabulary}
                onChange={chooseTagFilter}
              />
            )}
          </div>
        )}
        <div
          className="attachment-list-scroll"
          ref={list}
          onScroll={(event) => {
            if (restoringScroll.current) {
              sawRestoreScroll.current = true;
              return;
            }
            const top = event.currentTarget.scrollTop;
            if (clampedRestore.current !== null) {
              const ignored = clampedRestore.current;
              clampedRestore.current = null;
              if (top === ignored) return;
            }
            // Moving the list before the restore means the person took over.
            scrollRestored.current = true;
            scrolled.current = top;
            const place = places?.recall("attachments", FILES_PLACE_KEY);
            if (place)
              places?.remember("attachments", FILES_PLACE_KEY, {
                ...place,
                scroll: scrolled.current,
              });
          }}
        >
          {countFailure && (
            <FailureAlert
              failure={countFailure}
              onRetry={retryCounts}
              size="compact"
            />
          )}
          {staleFailure && (
            <FailureAlert
              failure={staleFailure}
              onRetry={retryStale}
              size="compact"
            />
          )}
          {storageFailure && (
            <FailureAlert size="compact" {...storageFailure} />
          )}
          <StorageChecks value={storageChecks}>{body}</StorageChecks>
        </div>
      </section>
      {(!libraryEmpty || selection) && (
        <section
          className="attachment-detail-pane"
          aria-label={sheet ? "Contact sheet" : "File preview"}
          hidden={narrow && !selection}
        >
          {sheet ? (
            <AttachmentContactSheet
              source={
                sheetHome?.kind === sheet.source.kind &&
                sheetHome.id === sheet.source.id
                  ? sheetHome
                  : sheet.source
              }
              rows={sheetRows}
              {...(missingStack && {
                emptyTitle: "This stack is no longer in the results",
              })}
              failure={sheetSet.failure}
              onRetry={sheetSet.retry}
              onBack={closePreview}
              backLabel="Back to Files"
              onBrowse={setWalkFile}
              onSelect={selectSheetTile}
              onOpenPlan={onOpenPlan}
            />
          ) : selected ? (
            <AttachmentPreviewPane
              file={selected}
              active={active}
              renameRequest={chosenFile?.renameRequest ?? 0}
              onRenameRequestHandled={() =>
                setSelection((previous) =>
                  previous?.kind === "file" && previous.renameRequest > 0
                    ? { ...previous, renameRequest: 0 }
                    : previous,
                )
              }
              paneWidth={
                narrow
                  ? undefined
                  : {
                      expanded,
                      toggle: () =>
                        setPreference(
                          "openFiles",
                          expanded ? "split" : "expanded",
                        ),
                    }
              }
              initialHome={
                setMember && "home" in setMember ? setMember.home : undefined
              }
              onOpenViewer={(file, opener) =>
                setViewer({
                  file,
                  files: previewSet ? browseFilesFor(file) : null,
                  opener,
                })
              }
              onOpenHome={(home) => openHome(home, selected)}
              onOpenPlan={onOpenPlan}
              notice={
                currentSet.failure && (
                  <FailureAlert
                    failure={currentSet.failure}
                    onRetry={currentSet.retry}
                    size="compact"
                  />
                )
              }
              browse={
                (expanded || contactSet?.ids || groupedByTag) &&
                previewSet &&
                (!currentSet.failure || setMember)
                  ? {
                      files: browseFilesFor(selected),
                      onSelect: (file) =>
                        setSelection((previous) =>
                          previous?.kind === "file"
                            ? { ...previous, file, renameRequest: 0 }
                            : previous,
                        ),
                    }
                  : undefined
              }
              onClose={closePreview}
              onMissing={() => setSelection(null)}
              onRenamed={(file) =>
                setSelection((previous) =>
                  previous?.kind === "file" && previous.file.id === file.id
                    ? { ...previous, file }
                    : previous,
                )
              }
              onCommandsChange={setPreviewCommands}
              onChanged={changed}
              menuItems={fileActions(selected, true)}
            />
          ) : (
            (showCurrent ? hasCurrentFiles : visibleFiles.length > 0) && (
              <EmptyState
                size="hint"
                className="flex-1"
                title={emptyCopy("attachments-select").title}
              />
            )
          )}
        </section>
      )}
      {viewer && (
        <AttachmentPreview
          target={{ id: viewer.file.id, initial: viewer.file }}
          opener={viewer.opener}
          fallbackFocus={() =>
            listShown
              ? (list.current?.querySelector<HTMLElement>(
                  "[data-slot='attachment-row'][aria-current='true']",
                ) ?? listPane.current)
              : null
          }
          browse={{
            files: viewer.files ?? [viewer.file],
            onSelect: (file) => setViewer({ ...viewer, file }),
          }}
          onClose={() => setViewer(null)}
        />
      )}
      {sheet && walkFile && !walkFileExcluded && (
        <AttachmentPreview
          target={{ id: walkFile.id, initial: walkFile }}
          {...(sheetRows && {
            browse: {
              files: sheetRows.map(({ attachment }) => attachment),
              onSelect: setWalkFile,
            },
          })}
          onClose={() => setWalkFile(null)}
        />
      )}
      <AttachmentPicker
        purpose="store"
        open={picker}
        onOpenChange={setPicker}
        onPick={async () => {
          changed();
        }}
      />
      {duplicates && (
        <DuplicateAttachmentDialog
          onClose={() => setDuplicates(false)}
          returnFocus={libraryActions}
          onMerged={changed}
        />
      )}
      {cleanup && (
        <AttachmentCleanup
          onClose={() => setCleanup(false)}
          onChanged={changed}
          onMoved={(moved) =>
            statusLine.show({
              message:
                moved.length === 1
                  ? `Moved ${moved[0]?.display_name ?? "1 file"} to quarantine`
                  : `Moved ${moved.length} files to quarantine`,
              undo: async () => {
                const RESTORE_BATCH = 8;
                for (let i = 0; i < moved.length; i += RESTORE_BATCH) {
                  await Promise.all(
                    moved
                      .slice(i, i + RESTORE_BATCH)
                      .map((file) =>
                        attachments.restore(file.id, crypto.randomUUID()),
                      ),
                  );
                }
                changed();
              },
            })
          }
        />
      )}
      {purging && (
        <PurgeAttachment
          key={purging.id}
          file={purging}
          onClose={() => setPurging(null)}
          onChanged={changed}
          onPurged={() => {
            statusLine.show({
              message: `Deleted ${purging.display_name} permanently`,
            });
            if (selected?.id === purging.id) setSelection(null);
          }}
        />
      )}
      {removing && (
        <RemoveRemoteAttachment
          file={removing}
          onClose={() => setRemoving(null)}
          onChanged={() => {
            changed();
            if (selected?.id === removing.id) setSelection(null);
          }}
          onRemovedFocus={() => addTrigger.current?.focus()}
        />
      )}
    </div>
  );
}

type RowAction =
  | "open"
  | "rename"
  | "download"
  | "restore"
  | "copyLink"
  | "export"
  | "removeRemote"
  | "purge";

type RowProps = Parameters<typeof AttachmentRow>[0];

/** A file row that draws again only when something it shows changed. */
const LibraryRow = memo(function LibraryRow({
  row,
  stack,
  occurrenceId,
  tagsFor,
  act,
  ...props
}: Omit<RowProps, "tags" | `on${string}`> & {
  stack: AttachmentStack | undefined;
  tagsFor: (names: readonly string[]) => RowProps["tags"];
  act: (
    action: RowAction,
    file: Attachment,
    stack?: AttachmentStack,
    occurrenceId?: string,
  ) => void;
  /** Its time reads differently tomorrow. */
  today: number;
}) {
  const file = row.attachment;
  const tags = useMemo(() => tagsFor(row.tags ?? []), [tagsFor, row.tags]);
  const run = (action: RowAction) => () =>
    act(action, file, stack, occurrenceId);
  return (
    <AttachmentRow
      {...props}
      row={row}
      tags={tags}
      {...(occurrenceId && { occurrenceId })}
      onOpen={run("open")}
      onRename={run("rename")}
      onDownload={run("download")}
      onRestore={run("restore")}
      onCopyLink={run("copyLink")}
      onExport={run("export")}
      onRemoveRemote={run("removeRemote")}
      onPurge={run("purge")}
    />
  );
}, sameRowProps);

function NoSearchResults({
  search,
  fileType,
  onClearSearch,
}: {
  search: string;
  fileType: AttachmentBrowseType;
  onClearSearch: () => void;
}) {
  const copy = emptyCopy("attachments-search", {
    query: search,
    name: fileType === "all" ? "All files" : FILE_TYPE_LABELS[fileType],
  });
  return (
    <EmptyState
      role="status"
      icon={<DesktopIcon name="SearchX" size={20} />}
      title={copy.title}
      description={copy.sentence}
      action={
        <Button variant="outline" size="sm" onClick={onClearSearch}>
          {copy.action}
        </Button>
      }
    />
  );
}
