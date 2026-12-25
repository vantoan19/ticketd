import { open as chooseFile } from "@tauri-apps/plugin-dialog";
import { useDeferredValue, useEffect, useState } from "react";
import type { Places } from "@/app/navigation";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { useContainerWidth } from "@/features/tabs/use-container-width";
import { artifacts, type ArtifactSource } from "@/lib/api/artifacts";
import { skip, usePagedRead, useRead } from "@/lib/workspace-reads";
import { ArtifactDetails, type ArtifactLinkTargets } from "./ArtifactDetails";
import { ArtifactLibrary } from "./ArtifactLibrary";
import { artifactLibraryRead, artifactRead } from "./artifact-reads";
import {
  ARTIFACTS_PLACE_KEY,
  freshArtifactsPlace,
  type ArtifactsPlace,
} from "./artifacts-place";
import { ArtifactViewer } from "./ArtifactViewer";
import type { ArtifactTarget } from "./organize/artifact-record";
import { useArtifactArrival } from "./organize/use-artifact-arrival";
import { RefreshFailed } from "./RefreshFailed";
import { SaveArtifactDialog } from "./SaveArtifactDialog";
import { useArtifactWrite } from "./use-artifact-write";
import "./artifacts.css";

/** Below this width the library and the open Artifact take turns. */
const ONE_PANE = 810;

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
  record = null,
  target = null,
  onRecord,
}: {
  places: ArtifactsStore;
  links: ArtifactLinkTargets;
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
    onOpen: (open) => change({ open }),
    onRecord,
  });

  const { connect, width } = useContainerWidth();
  const narrow = width > 0 && width < ONE_PANE;
  const byProject = place.byProject ?? false;
  const [member, setMember] = useState<string | null>(null);
  const [versionsOpen, setVersionsOpen] = useState(false);
  const [saving, setSaving] = useState<ArtifactSource | null>(null);
  const [retrying, setRetrying] = useState(false);

  const { write, failure } = useArtifactWrite();
  const filters = useDeferredValue(place.filters);
  const list = usePagedRead(artifactLibraryRead, filters, {
    keepPreviousData: true,
  });
  const first = list.value?.entries[0]?.id;
  const openId = place.open?.id ?? (narrow ? undefined : first);
  const view = useRead(
    artifactRead,
    openId ? { id: openId, version: place.open?.version ?? null } : skip,
  );

  const show = (id: string | null, version: string | null = null) => {
    setMember(null);
    change({
      open: id ? { id, version } : null,
      ...(id === null && { details: false, expanded: false }),
    });
  };
  const showLibrary = narrow ? !place.open : !place.expanded;
  const showViewer = narrow ? Boolean(place.open) : true;
  const stale =
    (list.failure && list.value) || (view.failure && view.value)
      ? () => {
          void list.retry();
          void view.retry();
        }
      : null;

  async function add() {
    const path = await chooseFile({ multiple: false, directory: false });
    if (typeof path === "string") setSaving({ kind: "path", path });
  }

  return (
    <div
      ref={connect}
      className="artifacts-page"
      data-narrow={narrow || undefined}
    >
      {stale && <RefreshFailed onRetry={stale} />}
      {showLibrary && (
        <ArtifactLibrary
          list={list}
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
        <div className="artifacts-main">
          {failure && <FailureAlert size="compact" failure={failure} />}
          {view.value ? (
            <ArtifactViewer
              view={view.value}
              member={member}
              entry={entry}
              details={place.details}
              expanded={place.expanded}
              narrow={narrow}
              versionsOpen={versionsOpen}
              onVersionsOpen={setVersionsOpen}
              onBack={() => show(null)}
              onVersion={(version) => show(view.value!.id, version)}
              onMember={setMember}
              onFavorite={() =>
                void write(() =>
                  artifacts.setFavorite(view.value!.id, !view.value!.favorite),
                )
              }
              onRestored={() =>
                change({
                  filters: { ...place.filters, view: "all" },
                  open: { id: view.value!.id, version: null },
                })
              }
              onDetails={() => change({ details: !place.details })}
              onExpanded={() =>
                change({
                  expanded: !place.expanded,
                  ...(place.expanded && { details: false }),
                  ...(openId && { open: { id: openId, version: null } }),
                })
              }
            />
          ) : view.failure ? (
            <FailureState failure={view.failure} onRetry={view.retry} />
          ) : null}
        </div>
      )}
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
          retrying={retrying}
          links={links}
          onKeepOpen={() =>
            change({
              open: {
                id: view.value!.id,
                version: place.open?.version ?? null,
              },
            })
          }
          onMember={setMember}
          onVersion={(version) => show(view.value!.id, version)}
          onHistory={() => setVersionsOpen(true)}
          onRetry={() => {
            setRetrying(true);
            void view.retry().finally(() => setRetrying(false));
          }}
          onClose={() => change({ details: false })}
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
        />
      )}
    </div>
  );
}
