import { open as chooseFile } from "@tauri-apps/plugin-dialog";
import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import type { Places } from "@/app/navigation";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { useContainerWidth } from "@/features/tabs/use-container-width";
import type {
  ArtifactAttempt,
  ArtifactLibraryAttempt,
} from "@/lib/api/artifact-attempts";
import { artifacts, type ArtifactSource } from "@/lib/api/artifacts";
import { useSteady } from "@/lib/steady";
import { skip, usePagedRead, useRead } from "@/lib/workspace-reads";
import { ArtifactDetails, type ArtifactLinkTargets } from "./ArtifactDetails";
import { ArtifactLibrary } from "./ArtifactLibrary";
import { artifactLibraryRead, artifactRead } from "./artifact-reads";
import { followsCurrent } from "./artifact-words";
import { ArtifactStage } from "./ArtifactStage";
import {
  ARTIFACTS_PLACE_KEY,
  freshArtifactsPlace,
  type ArtifactsPlace,
} from "./artifacts-place";
import { ArtifactViewer } from "./ArtifactViewer";
import { useTimeLine } from "./design/versions/use-time-line";
import { useArtifactDiscussions } from "./discussion/use-artifact-discussions";
import { PreviewDiscussionContext } from "./preview-discussion";
import type { ArtifactTarget } from "./organize/artifact-record";
import { useArtifactArrival } from "./organize/use-artifact-arrival";
import { HistoryDialogs, type HistoryDialog } from "./history/HistoryDialogs";
import { VersionHistory } from "./history/VersionHistory";
import { RefreshFailed } from "./RefreshFailed";
import { SaveArtifactDialog } from "./SaveArtifactDialog";
import { useArtifactWrite } from "./use-artifact-write";
import { MissingFilesContext, useMissingFiles } from "./use-missing-files";
import { useShownPlace } from "./use-shown-place";
import { AttemptStage, type AttemptActions } from "./writing/AttemptStage";
import { NewAttemptViewer } from "./writing/NewAttemptViewer";
import {
  artifactAttemptRead,
  artifactAttemptsRead,
  artifactLibraryAttemptsRead,
  useReadWhileWriting,
} from "./writing/writing-reads";
import "./artifacts.css";

/** Below this width the library and the open Artifact take turns. */
const ONE_PANE = 810;
/** Narrower than these, an open panel covers the Artifact instead of standing beside it. */
const DISCUSSION_BESIDE = 744;
const PANEL_BESIDE = 670;
const EMPTY_ATTEMPTS: ArtifactLibraryAttempt[] = [];
const EMPTY_WRITING_ATTEMPTS: ArtifactAttempt[] = [];

export interface ArtifactsStore {
  recall: (
    destination: "artifacts",
    key: string,
  ) => Places["artifacts"] | undefined;
  remember: (
    destination: "artifacts",
    key: string,
    place: ArtifactsPlace,
  ) => void;
}

export function ArtifactsPage({
  places,
  links,
  onOpenChat,
  record = null,
  target = null,
  onRecord,
}: {
  places: ArtifactsStore;
  links: ArtifactLinkTargets;
  /** Open the Chat that was writing an attempt. */
  onOpenChat: (chatId: string) => void;
  /** The Artifact that Back, Forward or a link names for this step. */
  record?: string | null;
  target?: ArtifactTarget | null;
  /** The open Artifact changed here; the step of the history takes it. */
  onRecord?: (record: string | null) => void;
}) {
  const [place, setPlace] = useState(
    () =>
      places.recall("artifacts", ARTIFACTS_PLACE_KEY) ?? freshArtifactsPlace,
  );
  useEffect(() => {
    places.remember("artifacts", ARTIFACTS_PLACE_KEY, place);
  }, [places, place]);
  const change = useCallback(
    (next: Partial<ArtifactsPlace>) =>
      setPlace((current) => ({ ...current, ...next })),
    [],
  );

  const entry = useArtifactArrival({
    record,
    target,
    open: place.open,
    onOpen: (open, choose, expand) =>
      change({
        open,
        ...(expand && { expanded: true }),
        ...(choose && { history: true, details: false, discussion: false }),
      }),
    onRecord,
  });

  const { connect, width } = useContainerWidth();
  const narrow = width > 0 && width < ONE_PANE;
  const discussionCovers = width > 0 && width < DISCUSSION_BESIDE;
  const panelCovers = width > 0 && width < PANEL_BESIDE;
  const byProject = place.byProject ?? false;
  const [dialog, setDialog] = useState<HistoryDialog | null>(null);
  const [saving, setSaving] = useState<ArtifactSource | null>(null);
  const shownDialog: HistoryDialog | null =
    dialog ??
    (place.draft
      ? { kind: "newer", draftId: place.draft, reopened: false }
      : null);

  const { write, failure } = useArtifactWrite();
  const main = useRef<HTMLDivElement>(null);
  const filters = useDeferredValue(place.filters);
  const list = usePagedRead(artifactLibraryRead, filters, {
    keepPreviousData: true,
  });
  const entries = list.value?.entries;
  // With nothing opened, the first Artifact shows. It stays when a newer one arrives.
  const [suggested, setSuggested] = useState<string>();
  const first = entries?.some((entry) => entry.id === suggested)
    ? suggested
    : entries?.[0]?.id;
  if (first !== suggested) setSuggested(first);
  const openId = place.open ? place.open.id : narrow ? undefined : first;
  const libraryAttempts = useRead(artifactLibraryAttemptsRead, filters, {
    keepPreviousData: true,
  });
  const attempts = useRead(artifactAttemptsRead, openId || skip);
  // An Artifact that is followed shows what is being written or was not saved.
  const writing = place.open?.attempt
    ? attempts.value?.find((each) => each.id === place.open?.attempt)
    : place.open?.version
      ? undefined
      : (attempts.value?.find((each) => each.state === "writing") ??
        attempts.value?.find((each) => each.reason === "save_failed"));
  const created = useRead(
    artifactAttemptRead,
    place.open?.attempt && !place.open.id ? place.open.attempt : skip,
  );
  const listed = libraryAttempts.value ?? EMPTY_ATTEMPTS;
  useReadWhileWriting(
    listed.some((each) => each.attempt.state === "writing") ||
      writing?.state === "writing",
    async () => {
      await Promise.all([libraryAttempts.retry(), attempts.retry()]);
    },
  );
  const openVersion = place.open?.version ?? null;
  const artifactReadArgs = useMemo(
    () => (openId ? { id: openId, version: openVersion } : skip),
    [openId, openVersion],
  );
  const view = useRead(artifactRead, artifactReadArgs, {
    keepPreviousData: true,
  });
  // The shown version stays until another one of the same Artifact is read, so
  // choosing one from the history keeps the history, and the focus in it.
  const opened = view.value?.id === openId ? view.value : undefined;
  const missingFiles = useMissingFiles(opened);
  const shown = useShownPlace(opened);
  const { member } = shown;
  // A link that arrives says where to go instead of the place a comment led to.
  const [linked, setLinked] = useState(target?.key);
  if (linked !== target?.key) {
    setLinked(target?.key);
    shown.leavePlace();
  }
  const at = shown.entry ?? entry;

  const show = (
    id: string | null,
    version: string | null = null,
    attempt?: string,
  ) => {
    shown.reset();
    change({
      open: id !== null ? { id, version, ...(attempt && { attempt }) } : null,
      ...(id === null && {
        details: false,
        history: false,
        discussion: false,
        expanded: false,
      }),
    });
  };
  const openedId = opened?.id;
  const openedCover = useMemo(
    () =>
      openedId
        ? (entries?.find((entry) => entry.id === openedId)?.thumbnail ?? null)
        : null,
    [entries, openedId],
  );
  const knownTags = useMemo(
    () => [...new Set(entries?.flatMap((entry) => entry.tags) ?? [])],
    [entries],
  );
  const discussion = useArtifactDiscussions({
    view: opened ?? null,
    member,
    cover: openedCover,
    open: Boolean(place.discussion),
    narrow: discussionCovers,
    onOpenChange: (open) => {
      // The time line stays: the conversation stands beside it.
      if (open)
        change({
          discussion: true,
          details: false,
          ...(opened?.artifact_type !== "design" && { history: false }),
        });
      // Uncovered at once, so the button under the panel can take focus back.
      else flushSync(() => change({ discussion: false }));
    },
    onOpenVersion: (id, version) =>
      // The current version is followed, not held.
      show(
        id,
        opened?.id === id && followsCurrent(opened, version) ? null : version,
      ),
    onReviewDraft: (draftId) =>
      setDialog({ kind: "newer", draftId, reopened: true }),
    onShowPlace: (spot) => {
      if (!opened) return;
      const { id, current_version_id } = opened;
      const version =
        spot.versionId === current_version_id ? null : spot.versionId;
      change({ open: { id, version } });
      shown.goTo(spot);
    },
  });
  // A Design's versions are a time line on its canvas; the column is one step
  // further, for what the line does not carry.
  const lined = opened?.artifact_type === "design" && !writing;
  const [allVersions, setAllVersions] = useState(false);
  const column = place.history && (!lined || allVersions);
  const timeLine = useTimeLine({
    view: lined ? opened : undefined,
    asked: place.history,
    onAsked: (open) => {
      setAllVersions(false);
      change({ history: open, ...(open && { details: false }) });
    },
    onVersion: (version) => opened && show(opened.id, version),
    onDialog: setDialog,
    onSend: discussion.sendVersion,
    onAll: () => {
      setAllVersions(true);
      discussion.hide();
      change({ history: true, details: false });
    },
  });
  const showLibrary = narrow ? !place.open : !place.expanded;
  const showViewer = narrow ? Boolean(place.open) : true;
  // A new Artifact's attempt that was saved gives way to the Artifact.
  const savedId =
    created.value?.state === "finished" ? created.value.artifact_id : null;
  if (savedId) show(savedId);
  const stale =
    (list.failure && list.value) || (view.failure && opened)
      ? () => {
          void list.retry();
          void view.retry();
        }
      : null;

  const handleOpenCurrentAttempt = useSteady(() => {
    if (opened) show(opened.id, opened.current_version_id);
  });
  const handleKeepAttempt = useSteady(() => {
    if (writing) show(openId!, null, writing.id);
  });
  const handleSavedAttempt = useSteady(
    (artifactId: string, versionId: string) => show(artifactId, versionId),
  );
  const handleDiscardedAttempt = useSteady(() => show(openId || null));
  const handleOpenChatSteady = useSteady(onOpenChat);
  const attemptActions = useMemo<AttemptActions>(
    () => ({
      onOpenCurrent: handleOpenCurrentAttempt,
      onKeep: handleKeepAttempt,
      onSaved: handleSavedAttempt,
      onDiscarded: handleDiscardedAttempt,
      onOpenChat: handleOpenChatSteady,
    }),
    [
      handleOpenCurrentAttempt,
      handleKeepAttempt,
      handleSavedAttempt,
      handleDiscardedAttempt,
      handleOpenChatSteady,
    ],
  );
  const viewerAttempt = useMemo(
    () =>
      writing && opened
        ? {
            // While it is written or waits, the header names current.
            number:
              writing.state === "unfinished" && writing.reason !== "save_failed"
                ? writing.number
                : undefined,
            stage: (
              <AttemptStage attempt={writing} view={opened} {...attemptActions}>
                <ArtifactStage
                  view={opened}
                  expanded={place.expanded}
                  entry={at}
                />
              </AttemptStage>
            ),
          }
        : undefined,
    [writing, opened, attemptActions, place.expanded, at],
  );

  async function add() {
    const path = await chooseFile({ multiple: false, directory: false });
    if (typeof path === "string") setSaving({ kind: "path", path });
  }

  const handleOpenAttempt = useSteady((id: string) => show("", null, id));
  const handleFilters = useCallback(
    (next: ArtifactsPlace["filters"]) => change({ filters: next }),
    [change],
  );
  const handleByProject = useCallback(
    (grouped: boolean) => change({ byProject: grouped }),
    [change],
  );
  const handleGallery = useCallback(
    () => setPlace((current) => ({ ...current, gallery: !current.gallery })),
    [],
  );
  const handleAdd = useSteady(() => {
    void add();
  });
  const handleOpen = useSteady((id: string) => show(id));

  return (
    <div
      ref={connect}
      className="artifacts-page"
      data-narrow={narrow || undefined}
      data-panel-covers={panelCovers || undefined}
      data-discussion-covers={discussionCovers || undefined}
    >
      {stale && <RefreshFailed onRetry={stale} />}
      {showLibrary && (
        <ArtifactLibrary
          list={list}
          attempts={listed}
          selectedAttempt={
            place.open && !place.open.id ? (place.open.attempt ?? null) : null
          }
          onOpenAttempt={handleOpenAttempt}
          filters={place.filters}
          byProject={byProject}
          gallery={place.gallery}
          selected={narrow ? null : (openId ?? null)}
          onFilters={handleFilters}
          onByProject={handleByProject}
          onGallery={handleGallery}
          onAdd={handleAdd}
          onOpen={handleOpen}
        />
      )}
      {showViewer && (
        <div
          ref={main}
          className="artifacts-main"
          inert={
            (panelCovers && (place.details || column)) ||
            (discussionCovers && place.discussion && !discussion.aside)
          }
        >
          {failure && <FailureAlert size="compact" failure={failure} />}
          {place.open && !place.open.id && place.open.attempt ? (
            <NewAttemptViewer
              detail={created}
              narrow={narrow}
              onBack={() => show(null)}
              actions={attemptActions}
            />
          ) : opened ? (
            <MissingFilesContext value={missingFiles}>
              <PreviewDiscussionContext.Provider value={discussion.preview}>
                <ArtifactViewer
                  discussionButton={discussion.button}
                  onCompare={discussion.hide}
                  attempt={viewerAttempt}
                  view={opened}
                  member={member}
                  entry={at}
                  details={place.details}
                  expanded={place.expanded}
                  narrow={narrow}
                  history={column}
                  timeLine={timeLine}
                  onHistory={() => {
                    discussion.hide();
                    change({ history: !place.history, details: false });
                  }}
                  onDialog={setDialog}
                  onBack={() => show(null)}
                  onVersion={(version) => show(opened.id, version)}
                  onMember={shown.openMember}
                  onFavorite={() =>
                    void write(() =>
                      artifacts.setFavorite(opened.id, !opened.favorite),
                    )
                  }
                  onRestored={() =>
                    change({
                      filters: { ...place.filters, view: "all" },
                      open: { id: opened.id, version: null },
                    })
                  }
                  onDetails={() => {
                    discussion.hide();
                    change({ details: !place.details, history: false });
                  }}
                  onExpanded={() =>
                    change({
                      expanded: !place.expanded,
                      ...(place.expanded && { details: false, history: false }),
                      ...(openId && { open: { id: openId, version: null } }),
                    })
                  }
                />
              </PreviewDiscussionContext.Provider>
            </MissingFilesContext>
          ) : view.failure ? (
            <FailureState failure={view.failure} onRetry={view.retry} />
          ) : null}
        </div>
      )}
      {showViewer && discussion.panel}
      {showViewer && discussion.dialog}
      {place.details && opened && showViewer && (
        <ArtifactDetails
          view={opened}
          cover={openedCover}
          member={member}
          knownTags={knownTags}
          missingFiles={missingFiles}
          links={links}
          onKeepOpen={() =>
            change({
              open: {
                id: opened.id,
                version: place.open?.version ?? null,
              },
            })
          }
          onMember={(name) => {
            shown.openMember(name);
            // Where only one fits, they cover the File that was asked for.
            if (panelCovers) change({ details: false });
          }}
          onVersion={(version) => show(opened.id, version)}
          onHistory={() =>
            change({ history: true, details: false, discussion: false })
          }
          narrow={panelCovers}
          onClose={() => {
            change({ details: false });
            // The panel covered its own button when the page is one pane wide.
            requestAnimationFrame(() =>
              main.current
                ?.querySelector<HTMLElement>(
                  '[aria-label="Artifact details"], [aria-label="More"]',
                )
                ?.focus(),
            );
          }}
        />
      )}
      {column && opened && showViewer && (
        <VersionHistory
          view={opened}
          attempts={attempts.value ?? EMPTY_WRITING_ATTEMPTS}
          shownAttempt={writing?.id ?? null}
          onAttempt={(id) => show(opened.id, null, id)}
          missingFiles={missingFiles}
          onVersion={(version) => show(opened.id, version)}
          onDialog={setDialog}
          onSend={discussion.sendVersion}
          narrow={panelCovers}
          onClose={() => {
            setAllVersions(false);
            // A Design's time line stays where it was.
            if (!lined) change({ history: false });
            requestAnimationFrame(() =>
              main.current
                ?.querySelector<HTMLElement>(".artifact-bar-button.is-version")
                ?.focus(),
            );
          }}
        />
      )}
      {shownDialog && opened && (
        <HistoryDialogs
          dialog={shownDialog}
          view={opened}
          cover={openedCover}
          onVersion={(version) => show(opened.id, version)}
          onOpenArtifact={(id) => show(id)}
          onClose={() => {
            setDialog(null);
            change({ draft: undefined });
          }}
        />
      )}
      {saving && (
        <SaveArtifactDialog
          source={saving}
          onClose={() => setSaving(null)}
          onSaved={(saved) => {
            setSaving(null);
            show(saved.id);
          }}
          onConflict={(saved, draftId, baseId) => {
            setSaving(null);
            // Back on the version the person worked from, with the viewer whole.
            show(saved.id, baseId);
            change({ expanded: true, details: false, history: false });
            setDialog({ kind: "newer", draftId, reopened: false });
          }}
        />
      )}
    </div>
  );
}
