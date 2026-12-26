import { open as chooseFile } from "@tauri-apps/plugin-dialog";
import { useDeferredValue, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { Places } from "@/app/navigation";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { useContainerWidth } from "@/features/tabs/use-container-width";
import { artifacts, type ArtifactSource } from "@/lib/api/artifacts";
import { skip, usePagedRead, useRead } from "@/lib/workspace-reads";
import { ArtifactDetails, type ArtifactLinkTargets } from "./ArtifactDetails";
import { ArtifactLibrary } from "./ArtifactLibrary";
import { artifactLibraryRead, artifactRead } from "./artifact-reads";
import { ArtifactStage } from "./ArtifactStage";
import {
  ARTIFACTS_PLACE_KEY,
  freshArtifactsPlace,
  type ArtifactsPlace,
} from "./artifacts-place";
import { ArtifactViewer } from "./ArtifactViewer";
import { useArtifactDiscussions } from "./discussion/use-artifact-discussions";
import { PreviewDiscussionContext } from "./preview-discussion";
import type { ArtifactTarget } from "./organize/artifact-record";
import { useArtifactArrival } from "./organize/use-artifact-arrival";
import { HistoryDialogs, type HistoryDialog } from "./history/HistoryDialogs";
import { VersionHistory } from "./history/VersionHistory";
import { RefreshFailed } from "./RefreshFailed";
import { SaveArtifactDialog } from "./SaveArtifactDialog";
import { useArtifactWrite } from "./use-artifact-write";
import { useMissingFiles } from "./use-missing-files";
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
  const change = (next: Partial<ArtifactsPlace>) =>
    setPlace((current) => ({ ...current, ...next }));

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
  const listed = libraryAttempts.value ?? [];
  useReadWhileWriting(
    listed.some((each) => each.attempt.state === "writing") ||
      writing?.state === "writing",
    async () => {
      await Promise.all([libraryAttempts.retry(), attempts.retry()]);
    },
  );
  const view = useRead(
    artifactRead,
    openId ? { id: openId, version: place.open?.version ?? null } : skip,
  );
  const missingFiles = useMissingFiles(view.value);
  const shown = useShownPlace(view.value);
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
  const discussion = useArtifactDiscussions({
    view: view.value ?? null,
    member,
    cover:
      list.value?.entries.find((entry) => entry.id === view.value?.id)
        ?.thumbnail ?? null,
    open: Boolean(place.discussion),
    narrow: discussionCovers,
    onOpenChange: (open) => {
      if (open) change({ discussion: true, details: false, history: false });
      // Uncovered at once, so the button under the panel can take focus back.
      else flushSync(() => change({ discussion: false }));
    },
    onOpenVersion: (id, version) => show(id, version),
    onReviewDraft: (draftId) =>
      setDialog({ kind: "newer", draftId, reopened: true }),
    onShowPlace: (spot) => {
      if (!view.value) return;
      const { id, current_version_id } = view.value;
      const version =
        spot.versionId === current_version_id ? null : spot.versionId;
      change({ open: { id, version } });
      shown.goTo(spot);
    },
  });
  const showLibrary = narrow ? !place.open : !place.expanded;
  const showViewer = narrow ? Boolean(place.open) : true;
  // A new Artifact's attempt that was saved gives way to the Artifact.
  const savedId =
    created.value?.state === "finished" ? created.value.artifact_id : null;
  if (savedId) show(savedId);
  const stale =
    (list.failure && list.value) || (view.failure && view.value)
      ? () => {
          void list.retry();
          void view.retry();
        }
      : null;

  const attemptActions: AttemptActions = {
    onOpenCurrent: () => {
      if (view.value) show(view.value.id, view.value.current_version_id);
    },
    onKeep: () => {
      if (writing) show(openId!, null, writing.id);
    },
    onSaved: (artifactId, versionId) => show(artifactId, versionId),
    onDiscarded: () => show(openId || null),
    onOpenChat,
  };

  async function add() {
    const path = await chooseFile({ multiple: false, directory: false });
    if (typeof path === "string") setSaving({ kind: "path", path });
  }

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
          onOpenAttempt={(id) => show("", null, id)}
          filters={place.filters}
          byProject={byProject}
          gallery={place.gallery}
          selected={narrow ? null : (openId ?? null)}
          onFilters={(next) => change({ filters: next })}
          onByProject={(grouped) => change({ byProject: grouped })}
          onGallery={() => change({ gallery: !place.gallery })}
          onAdd={() => void add()}
          onOpen={(id) => show(id)}
        />
      )}
      {showViewer && (
        <div
          ref={main}
          className="artifacts-main"
          inert={
            (panelCovers && (place.details || place.history)) ||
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
          ) : view.value ? (
            <PreviewDiscussionContext.Provider value={discussion.preview}>
              <ArtifactViewer
                discussionButton={discussion.button}
                onCompare={discussion.hide}
                attempt={
                  writing && {
                    // While it is written or waits, the header names current.
                    number:
                      writing.state === "unfinished" &&
                      writing.reason !== "save_failed"
                        ? writing.number
                        : undefined,
                    stage: (
                      <AttemptStage
                        attempt={writing}
                        view={view.value}
                        outline={false}
                        {...attemptActions}
                      >
                        <ArtifactStage
                          view={view.value}
                          expanded={place.expanded}
                          entry={at}
                        />
                      </AttemptStage>
                    ),
                  }
                }
                view={view.value}
                member={member}
                entry={at}
                details={place.details}
                expanded={place.expanded}
                narrow={narrow}
                history={place.history}
                onHistory={() => {
                  discussion.hide();
                  change({ history: !place.history, details: false });
                }}
                onDialog={setDialog}
                onBack={() => show(null)}
                onVersion={(version) => show(view.value!.id, version)}
                onMember={shown.openMember}
                onFavorite={() =>
                  void write(() =>
                    artifacts.setFavorite(
                      view.value!.id,
                      !view.value!.favorite,
                    ),
                  )
                }
                onRestored={() =>
                  change({
                    filters: { ...place.filters, view: "all" },
                    open: { id: view.value!.id, version: null },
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
          ) : view.failure ? (
            <FailureState failure={view.failure} onRetry={view.retry} />
          ) : null}
        </div>
      )}
      {showViewer && discussion.panel}
      {showViewer && discussion.dialog}
      {place.details && view.value && showViewer && (
        <ArtifactDetails
          view={view.value}
          cover={
            list.value?.entries.find((entry) => entry.id === view.value?.id)
              ?.thumbnail ?? null
          }
          member={member}
          knownTags={[
            ...new Set(list.value?.entries.flatMap((entry) => entry.tags)),
          ]}
          missingFiles={missingFiles}
          links={links}
          onKeepOpen={() =>
            change({
              open: {
                id: view.value!.id,
                version: place.open?.version ?? null,
              },
            })
          }
          onMember={(name) => {
            shown.openMember(name);
            // Where only one fits, they cover the File that was asked for.
            if (panelCovers) change({ details: false });
          }}
          onVersion={(version) => show(view.value!.id, version)}
          onHistory={() =>
            change({ history: true, details: false, discussion: false })
          }
          narrow={panelCovers}
          onClose={() => {
            change({ details: false });
            // The panel covered its own button when the page is one pane wide.
            requestAnimationFrame(() =>
              main.current
                ?.querySelector<HTMLElement>('[aria-label="Artifact details"]')
                ?.focus(),
            );
          }}
        />
      )}
      {place.history && view.value && showViewer && (
        <VersionHistory
          view={view.value}
          attempts={attempts.value ?? []}
          shownAttempt={writing?.id ?? null}
          onAttempt={(id) => show(view.value!.id, null, id)}
          missingFiles={missingFiles}
          onVersion={(version) => show(view.value!.id, version)}
          onDialog={setDialog}
          onSend={discussion.sendVersion}
          narrow={panelCovers}
          onClose={() => {
            change({ history: false });
            requestAnimationFrame(() =>
              main.current
                ?.querySelector<HTMLElement>(".artifact-bar-button.is-version")
                ?.focus(),
            );
          }}
        />
      )}
      {shownDialog && view.value && (
        <HistoryDialogs
          dialog={shownDialog}
          view={view.value}
          cover={
            list.value?.entries.find((entry) => entry.id === view.value?.id)
              ?.thumbnail ?? null
          }
          onVersion={(version) => show(view.value!.id, version)}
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
