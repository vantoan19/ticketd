import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { ListFilter, Paperclip, Plus, Search, SearchX } from "lucide-react";
import { FilterChip } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader, PaneHeaderButton } from "@/components/ui/list-header";
import { Pager } from "@/components/ui/pager";
import { NavigatorSearch } from "@/components/ui/navigator";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  useGroupedListFocus,
  usePagedGroup,
} from "@/components/ui/use-grouped-list";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import type { AttachmentPreviewCommands } from "./AttachmentPreview";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useStatusLine } from "@/components/ui/use-status-line";
import { emptyCopy } from "@/lib/empty-copy";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { setPreference, usePreferences } from "@/lib/preferences";
import { useWorkspaceChange } from "@/lib/workspace-change";
import {
  attachments,
  type Attachment,
  type AttachmentSearchResult,
  type AttachmentBrowseRow,
  type AttachmentBrowseSort,
  type AttachmentState,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useAvailability } from "@/features/sync-review/availability";
import { AttachmentCleanup } from "./AttachmentCleanup";
import { AttachmentPicker } from "./AttachmentPicker";
import { AttachmentPreviewPane } from "./AttachmentPreview";
import { AttachmentLibraryMenu } from "./AttachmentLibraryMenu";
import { AttachmentListRows } from "./AttachmentListRows";
import {
  attachmentEntryIds,
  type AttachmentStack,
} from "./attachment-list-entries";
import { AttachmentRow } from "./AttachmentRow";
import { PurgeAttachment } from "./PurgeAttachment";
import { RemoveRemoteAttachment } from "./RemoveRemoteAttachment";
import { purged } from "./file-words";
import {
  applyAttachmentOpens,
  useAttachmentOpenTimes,
} from "./attachment-opens";
import { attachmentRecentGroups } from "./attachment-recent-groups";
import { AttachmentWorkList } from "./AttachmentWorkList";
import { useAttachmentWork } from "./use-attachment-work";
import { ATTACHMENT_PAGE, useAttachmentSearch } from "./use-attachment-search";
import "./attachment-library.css";

const STATE_NAMES: Record<AttachmentState, string> = {
  all: "All files",
  in_use: "In use",
  unused: "Unused",
  quarantined: "Quarantined",
};

export type AttachmentCommands = {
  search: (() => void) | null;
  add: (() => void) | null;
  open: (() => void) | null;
  more: (() => void) | null;
  back: (() => void) | null;
};
export function AttachmentLibrary({
  onCommandsChange,
  onOpenPlan,
}: {
  onCommandsChange?: (commands: AttachmentCommands | null) => void;
  onOpenPlan?: (id: string) => void;
}) {
  return (
    <div className="attachment-library-host">
      <StatusLineRegion>
        <Library onCommandsChange={onCommandsChange} onOpenPlan={onOpenPlan} />
      </StatusLineRegion>
    </div>
  );
}

function Library({
  onCommandsChange,
  onOpenPlan,
}: {
  onCommandsChange: ((commands: AttachmentCommands | null) => void) | undefined;
  onOpenPlan: ((id: string) => void) | undefined;
}) {
  const statusLine = useStatusLine();
  const openSettings = useContext(SettingsNavigation);
  const [view, setView] = useState<"current" | "recent">("current");
  const [search, setSearch] = useState("");
  const [searching, setSearching] = useState(false);
  const [sort, setSort] = useState<AttachmentBrowseSort>("added");
  const [state, setState] = useState<AttachmentState>("all");
  const [limit, setLimit] = useState(ATTACHMENT_PAGE);
  const [picker, setPicker] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [cleanup, setCleanup] = useState(false);
  const [purging, setPurging] = useState<Attachment | null>(null);
  const [removing, setRemoving] = useState<Attachment | null>(null);
  const [selection, setSelection] = useState<{
    file: Attachment;
    anchor: string;
    renameRequest: number;
  } | null>(null);
  const selected = selection?.file ?? null;
  function selectFile(file: Attachment, rename = false) {
    setSelection((previous) => ({
      file,
      anchor: file.id,
      renameRequest: rename ? (previous?.renameRequest ?? 0) + 1 : 0,
    }));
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
  const listShown = !selected || (!narrow && !expanded);
  const anchor = expanded ? (selection?.anchor ?? null) : null;
  const revision = useWorkspaceChange();
  const [homeSet, setHomeSet] = useState<{
    anchor: string;
    rows: AttachmentBrowseRow[];
    failure: FailureDescription | null;
  } | null>(null);
  useEffect(() => {
    if (!anchor) return;
    let current = true;
    void attachments.homeSet(anchor).then(
      (rows) => {
        if (current) setHomeSet({ anchor, rows, failure: null });
      },
      (reason: unknown) => {
        if (current)
          setHomeSet((previous) => ({
            anchor,
            rows: previous?.anchor === anchor ? previous.rows : [],
            failure: describeFailure(reason, "load the file set"),
          }));
      },
    );
    return () => {
      current = false;
    };
  }, [anchor, refresh, revision]);
  const currentSet = homeSet?.anchor === anchor ? homeSet : null;
  const setMember = currentSet?.rows.find(
    ({ attachment }) => attachment.id === selected?.id,
  );
  const addTrigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const searchTrigger = useRef<HTMLButtonElement>(null);
  const [previewCommands, setPreviewCommands] =
    useState<AttachmentPreviewCommands | null>(null);
  const returnRow = useRef<string | null>(null);
  const closePreview = useCallback(() => {
    if (!selection) return;
    returnRow.current = selection.anchor;
    setSelection(null);
  }, [selection]);
  useLayoutEffect(() => {
    if (selected || !returnRow.current) return;
    const id = returnRow.current;
    returnRow.current = null;
    const rows = [
      ...(list.current?.querySelectorAll<HTMLButtonElement>(
        "[data-slot='attachment-row']",
      ) ?? []),
    ];
    (
      rows.find((row) => row.dataset.id === id) ?? searchTrigger.current
    )?.focus();
  }, [selected]);
  const closeSearch = () => {
    setSearch("");
    setSearching(false);
    requestAnimationFrame(() => searchTrigger.current?.focus());
  };
  const openSearch = useCallback(() => {
    if (!listShown) closePreview();
    setSearching(true);
  }, [listShown, closePreview]);
  const commands = useMemo<AttachmentCommands>(
    () => ({
      search: openSearch,
      add: () => setPicker(true),
      open: previewCommands?.open ?? null,
      more: previewCommands?.more ?? null,
      back: selected ? closePreview : null,
    }),
    [previewCommands, selected, closePreview, openSearch],
  );
  useEffect(() => {
    onCommandsChange?.(commands);
    return () => onCommandsChange?.(null);
  }, [commands, onCommandsChange]);
  const [hovered, setHovered] = useState(false);
  const [listFocused, setListFocused] = useState(false);
  const changed = () => setRefresh((value) => value + 1);
  const showCurrent = view === "current" && !searching;
  const showRecent = view === "recent" && !searching && state === "all";
  const holdLiveChanges = listShown && (hovered || listFocused);
  const { files, matches, loading, pending, error, answered, more, known } =
    useAttachmentSearch(
      search,
      state,
      null,
      limit,
      refresh,
      holdLiveChanges,
      !showCurrent && !showRecent,
      searching,
    );
  const openedHere = useAttachmentOpenTimes();
  const current = useAttachmentWork(
    showCurrent,
    refresh,
    holdLiveChanges,
    openedHere,
  );
  const incomingRevision = useWorkspaceChange();
  const [browseRevision, setBrowseRevision] = useState(incomingRevision);
  if (!holdLiveChanges && browseRevision !== incomingRevision)
    setBrowseRevision(incomingRevision);
  const readRecent = useCallback(
    (offset: number) => attachments.browse("all", sort, false, offset),
    [sort],
  );
  const recent = usePagedGroup({
    open: showRecent,
    readPage: readRecent,
    revision: `${browseRevision}:${refresh}`,
    loadAction: "load Recent files",
    pageSize: ATTACHMENT_PAGE,
  });
  const recentFiles = applyAttachmentOpens(recent.rows, openedHere);
  const recentGroups =
    sort === "added" ? attachmentRecentGroups(recentFiles) : [];
  const searchFolds = current.folds;
  const searchNames = useMemo(
    () => (matches ? applyAttachmentOpens(matches.names, openedHere) : []),
    [matches, openedHere],
  );
  const searchEntries = useMemo<AttachmentStack[]>(
    () =>
      matches?.homes.map(({ source, files }) => ({
        id: `stack:search:${source.kind}:${source.id}`,
        source,
        files: applyAttachmentOpens(files, openedHere),
      })) ?? [],
    [matches, openedHere],
  );
  const searchTotal = matches
    ? matches.names_count + matches.work_count
    : undefined;
  const hasSearchFiles = Boolean(searchTotal);
  const hasCurrentFiles = Boolean(
    current.work &&
    current.work.current + current.finishedCount + current.unusedCount > 0,
  );
  const libraryEmpty = showCurrent
    ? current.work !== null && !hasCurrentFiles
    : showRecent
      ? recent.loaded && !recent.failure && recentFiles.length === 0
      : !loading &&
        !error &&
        !hasSearchFiles &&
        files.length === 0 &&
        answered.search.trim() === "" &&
        answered.state === "all";
  const visibleFiles = showCurrent
    ? current.visibleFiles
    : showRecent
      ? recentFiles
      : matches
        ? [...searchNames, ...searchEntries.flatMap((entry) => entry.files)]
        : files;
  const availability = useAvailability(
    visibleFiles
      .filter(({ attachment }) => attachment.kind === "local_snapshot")
      .map(({ attachment }) => attachment.id),
  );
  const isThumbnailAvailable = (id: string) => {
    const state = availability.of(id)?.state;
    return (
      availability.known &&
      state !== "not_downloaded" &&
      state !== "downloading"
    );
  };
  const roving = useGroupedListFocus(
    list,
    showCurrent
      ? current.visibleIds
      : showRecent
        ? sort === "added"
          ? recentGroups.flatMap(({ entries }) =>
              attachmentEntryIds(entries, current.folds.isOpen),
            )
          : recentFiles.map(({ attachment }) => attachment.id)
        : matches
          ? attachmentEntryIds(
              [...searchNames, ...searchEntries],
              searchFolds.isOpen,
            )
          : files.map(({ attachment }) => attachment.id),
    "attachments-move",
    selected?.id,
  );
  function restore(file: Attachment) {
    void attachments
      .restore(file.id, crypto.randomUUID())
      .then(() => {
        changed();
        statusLine.show({
          message: `Restored ${file.display_name}`,
          undo: async () => {
            await attachments.quarantine(file.id, crypto.randomUUID());
            changed();
          },
        });
      })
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
  /** The library's own actions on a file, for its row menu and the preview's "…". */
  function fileActions(file: Attachment, inPreview: boolean) {
    const quarantined =
      Boolean(file.quarantined) && file.purge_state !== "purged";
    return (
      <>
        {!inPreview && (
          <>
            <DropdownMenuItem onSelect={() => selectFile(file)}>
              Open
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => selectFile(file, true)}>
              Rename…
            </DropdownMenuItem>
            {availability.of(file.id)?.state === "not_downloaded" && (
              <DropdownMenuItem onSelect={() => download(file)}>
                Download
              </DropdownMenuItem>
            )}
            {quarantined && !purged(file) && (
              <DropdownMenuItem onSelect={() => restore(file)}>
                Restore
              </DropdownMenuItem>
            )}
          </>
        )}
        {file.kind === "external_reference" && (
          <DropdownMenuItem onSelect={() => setRemoving(file)}>
            Remove from ticketd…
          </DropdownMenuItem>
        )}
        {quarantined && (
          <>
            {!inPreview && <DropdownMenuSeparator />}
            <DropdownMenuItem
              variant="destructive"
              onSelect={() => setPurging(file)}
            >
              {file.purge_state === "pending"
                ? "Finish deleting…"
                : "Delete permanently…"}
            </DropdownMenuItem>
          </>
        )}
      </>
    );
  }
  const query = answered.search.trim();
  const showAll = () => {
    setState("all");
    setLimit(ATTACHMENT_PAGE);
  };
  const header = (
    <PaneHeader
      title="Files"
      hideTitle
      titleEditor={
        searching ? (
          <NavigatorSearch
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
              label="Search files"
              shortcut={shortcutLabel("attachments-search")}
              aria-keyshortcuts={ariaKeyShortcuts("attachments-search")}
              onClick={() => setSearching(true)}
            >
              <Search />
            </IconButton>
          )}
          {(view === "recent" || searching) && (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <PaneHeaderButton
                  icon={<ListFilter aria-hidden="true" />}
                  label="Filters"
                />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuRadioGroup
                  value={state}
                  onValueChange={(next) => {
                    setState(next as AttachmentState);
                    setLimit(ATTACHMENT_PAGE);
                  }}
                >
                  {(Object.keys(STATE_NAMES) as AttachmentState[]).map(
                    (value) => (
                      <DropdownMenuRadioItem key={value} value={value}>
                        {STATE_NAMES[value]}
                      </DropdownMenuRadioItem>
                    ),
                  )}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
          <IconButton
            label="Add files"
            shortcut={shortcutLabel("attachments-add")}
            ref={addTrigger}
            aria-keyshortcuts={ariaKeyShortcuts("attachments-add")}
            onClick={() => setPicker(true)}
          >
            <Plus aria-hidden="true" />
          </IconButton>
          {(!libraryEmpty || openSettings) && (
            <AttachmentLibraryMenu
              sort={sort}
              onSort={(order) => {
                setSort(order);
                recent.resetPaging();
                setView("recent");
                showAll();
                if (searching) closeSearch();
              }}
              onCleanup={libraryEmpty ? undefined : () => setCleanup(true)}
              onSettings={
                openSettings ? () => openSettings("files") : undefined
              }
            />
          )}
        </>
      }
    >
      {!searching && (
        <SegmentedControl
          aria-label="Files view"
          className="auto-cols-auto"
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
      )}
    </PaneHeader>
  );
  const renderRow = (row: AttachmentSearchResult | AttachmentBrowseRow) => {
    const file = row.attachment;
    return (
      <AttachmentRow
        key={file.id}
        row={row}
        availability={availability.of(file.id)}
        availabilityKnown={availability.known}
        open={selected?.id === file.id}
        roving={roving.item(file.id)}
        onOpen={() => selectFile(file)}
        menu={fileActions(file, false)}
        query={matches ? query : ""}
      />
    );
  };
  const empty = (
    <EmptyState
      icon={<Paperclip />}
      title={emptyCopy("attachments").title}
      description={emptyCopy("attachments").sentence}
    />
  );
  const loadingFiles = (
    <EmptyState size="inline" role="status" description="Loading files…" />
  );
  let body;
  if (showCurrent) {
    if (current.failure && !current.work)
      body = <FailureState failure={current.failure} onRetry={changed} />;
    else if (!current.work) body = loadingFiles;
    else if (libraryEmpty) body = empty;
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
              isThumbnailAvailable={isThumbnailAvailable}
            />
          )}
          onCleanup={() => setCleanup(true)}
        />
      );
  } else if (showRecent) {
    if (recent.failure)
      body = <FailureState failure={recent.failure} onRetry={recent.retry} />;
    else if (!recent.loaded) body = loadingFiles;
    else if (libraryEmpty) body = empty;
    else
      body = (
        <>
          {recentGroups.map(({ id, label, entries }) => (
            <section key={id}>
              <h2 className="px-4 pb-1.5 pt-3.5 text-xs font-medium text-muted-foreground">
                {label}
              </h2>
              <AttachmentListRows
                entries={entries}
                folds={current.folds}
                label={label}
                item={roving.item}
                renderRow={renderRow}
                isThumbnailAvailable={isThumbnailAvailable}
              />
            </section>
          ))}
          {sort !== "added" && (
            <ul className="attachment-rows" aria-label="Files">
              {recentFiles.map(renderRow)}
            </ul>
          )}
          <Pager more={recent.more} noun="files" onMore={recent.showMore} />
        </>
      );
  } else if (error && !known)
    body = <FailureState failure={error} onRetry={changed} />;
  else if (loading) body = loadingFiles;
  else if (libraryEmpty) body = empty;
  else if (!files.length && !hasSearchFiles)
    body = (
      <NoFiles
        search={query}
        state={answered.state}
        onClearSearch={closeSearch}
        onShowAll={showAll}
      />
    );
  else
    body = (
      <>
        {matches ? (
          <div aria-busy={pending}>
            {matches.names_count > 0 && (
              <section aria-label="Names">
                <h2 className="attachment-search-heading">
                  Names <Count>{matches.names_count}</Count>
                </h2>
                <AttachmentListRows
                  entries={searchNames}
                  folds={searchFolds}
                  label="Name matches"
                  item={roving.item}
                  renderRow={renderRow}
                  isThumbnailAvailable={isThumbnailAvailable}
                />
              </section>
            )}
            {matches.work_count > 0 && (
              <section aria-label="In tickets and Plans">
                <h2 className="attachment-search-heading">
                  In tickets and Plans <Count>{matches.work_count}</Count>
                </h2>
                <AttachmentListRows
                  entries={searchEntries}
                  folds={searchFolds}
                  label="Matching work"
                  item={roving.item}
                  renderRow={renderRow}
                  isThumbnailAvailable={isThumbnailAvailable}
                  query={query}
                />
              </section>
            )}
          </div>
        ) : (
          <ul
            className="attachment-rows"
            aria-label="Files"
            aria-busy={pending}
          >
            {files.map(renderRow)}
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
  const staleReadFailure = showCurrent
    ? current.work && current.failure
    : known && error;
  return (
    <div
      className="attachment-workspace"
      ref={workspace}
      data-narrow={narrow || undefined}
      data-empty={libraryEmpty ? "" : undefined}
      onKeyDownCapture={(event) => {
        if (
          event.key === "Escape" &&
          searching &&
          listShown &&
          !(
            event.target instanceof HTMLElement &&
            event.target.closest("[role='dialog'], [role='menu']")
          )
        ) {
          event.preventDefault();
          event.stopPropagation();
          closeSearch();
        }
      }}
      onKeyDown={(event) => {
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
        } else if (event.key === "Escape" && selected) {
          event.preventDefault();
          event.stopPropagation();
          closePreview();
        }
      }}
    >
      <section
        className="attachment-list-pane"
        aria-label="Files"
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
        {!showCurrent && state !== "all" && !libraryEmpty && (
          <div className="attachment-chip-row">
            <FilterChip
              dimension="Show"
              value={STATE_NAMES[state]}
              removeLabel={`Remove filter ${STATE_NAMES[state]}`}
              onRemove={showAll}
            />
          </div>
        )}
        <div className="attachment-list-scroll" ref={list}>
          {staleReadFailure && (
            <FailureAlert
              failure={staleReadFailure}
              onRetry={changed}
              size="compact"
            />
          )}
          {body}
        </div>
      </section>
      {(!libraryEmpty || selected) && (
        <section
          className="attachment-detail-pane"
          aria-label="File preview"
          hidden={narrow && !selected}
        >
          {selected ? (
            <AttachmentPreviewPane
              file={selected}
              renameRequest={selection?.renameRequest ?? 0}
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
              initialHome={setMember?.home}
              onOpenPlan={onOpenPlan}
              notice={
                currentSet?.failure && (
                  <FailureAlert
                    failure={currentSet.failure}
                    onRetry={changed}
                    size="compact"
                  />
                )
              }
              browse={
                currentSet && (!currentSet.failure || setMember)
                  ? {
                      files: setMember
                        ? currentSet.rows.map(({ attachment }) =>
                            attachment.id === selected.id
                              ? selected
                              : attachment,
                          )
                        : [selected],
                      onSelect: (file) =>
                        setSelection(
                          (previous) =>
                            previous && { ...previous, file, renameRequest: 0 },
                        ),
                    }
                  : undefined
              }
              onClose={closePreview}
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
      <AttachmentPicker
        purpose="store"
        open={picker}
        onOpenChange={(open) => {
          setPicker(open);
          if (!open) changed();
        }}
        onPick={async () => {
          changed();
        }}
      />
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
                for (const file of moved)
                  await attachments.restore(file.id, crypto.randomUUID());
                changed();
              },
            })
          }
        />
      )}
      {purging && (
        <PurgeAttachment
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

/** The library has files, but none answer this search or filter. */
function NoFiles({
  search,
  state,
  onClearSearch,
  onShowAll,
}: {
  search: string;
  state: AttachmentState;
  onClearSearch: () => void;
  onShowAll: () => void;
}) {
  if (search) {
    const copy = emptyCopy("attachments-search", {
      query: search,
      name: STATE_NAMES[state],
    });
    return (
      <EmptyState
        icon={<SearchX />}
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
  const copy = emptyCopy(
    state === "in_use"
      ? "attachments-in-use"
      : state === "unused"
        ? "attachments-unused"
        : "attachments-quarantine",
  );
  return (
    <EmptyState
      icon={<SearchX />}
      title={copy.title}
      description={copy.sentence}
      action={
        <Button variant="outline" size="sm" onClick={onShowAll}>
          {copy.action}
        </Button>
      }
    />
  );
}
