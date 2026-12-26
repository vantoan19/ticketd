import { useContext, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { ArtifactDetails } from "../ArtifactDetails";
import { ArtifactStage } from "../ArtifactStage";
import { artifactRead, artifactVersionsRead } from "../artifact-reads";
import { followsCurrent, typeIcons } from "../artifact-words";
import { useArtifactDiscussions } from "../discussion/use-artifact-discussions";
import { useFetchMissing } from "../use-artifact-write";
import { EarlierVersion } from "../history/EarlierVersion";
import { tellApart } from "../history/history-words";
import { MemberFile } from "../MemberFile";
import { PreviewDiscussionContext } from "../preview-discussion";
import { RefreshFailed } from "../RefreshFailed";
import type { ViewerPlace } from "../viewer-place";
import { ArtifactPageNavigation } from "./artifact-open";
import { artifactCardRead } from "./chat-artifact-reads";
import "../artifacts.css";
import "./chat-artifacts.css";

type Props = {
  id: string;
  /** The version this tab shows; absent follows current. */
  version?: string | undefined;
  title?: string | undefined;
  /** Changes what this tab shows, and nothing else. */
  onVersion: (version: string | null) => void;
  onUpdateTitle?: ((title: string) => void) | undefined;
};

function VersionMenu({
  view,
  onVersion,
}: {
  view: ArtifactView;
  onVersion: Props["onVersion"];
}) {
  const versions = useRead(artifactVersionsRead, view.id);
  const all = versions.value ?? [];
  const saved = all.filter((each) => each.draft_base === null);
  const name = (number: number, id: string) => {
    const found = all.find((each) => each.id === id);
    const apart = found && tellApart(found, all);
    return `v${number}${apart ? ` · ${apart}` : ""}`;
  };
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="artifact-bar-button is-version"
          aria-label={`Version ${view.number}`}
        >
          {name(view.number, view.version_id)}
          <DesktopIcon name="ChevronDown" size={12} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuRadioGroup
          value={view.version_id}
          onValueChange={(id) =>
            onVersion(followsCurrent(view, id) ? null : id)
          }
        >
          {saved.map((each) => (
            <DropdownMenuRadioItem key={each.id} value={each.id}>
              {name(each.number, each.id)}
              {followsCurrent(view, each.id) && " · Current"}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** An Artifact in a tab beside a Chat, ticket or Plan. */
export function ArtifactTabStage({
  id,
  version,
  title,
  onVersion,
  onUpdateTitle,
}: Props) {
  const view = useRead(
    artifactRead,
    { id, version: version ?? null },
    { keepPreviousData: true },
  );
  const shown = view.value;
  const cover = useRead(
    artifactCardRead,
    shown ? { id, version: shown.version_id } : skip,
  );
  const page = useContext(ArtifactPageNavigation);
  const ticket = useContext(TicketNavigation);
  const plan = useContext(PlanNavigation);
  const openDocument = useContext(DocumentNavigation);
  // Details and Discussion take the same place, so one is open at most.
  const [panel, setPanel] = useState<"details" | "discussion" | null>(null);
  const [member, setMember] = useState<string | null>(null);
  const place = useRef<ViewerPlace | undefined>(undefined);
  // A place a comment led to; `turn` opens it again after the person moved on.
  const [shownPlace, setShownPlace] = useState<
    ViewerPlace & { turn: number }
  >();
  const detailsButton = useRef<HTMLButtonElement>(null);

  const section = useRef<HTMLElement>(null);
  // What was under the panel is inert now, so focus goes into the panel.
  useEffect(() => {
    if (panel !== "discussion") return;
    const open = section.current?.querySelector<HTMLElement>(
      ":scope > .artifact-discussions",
    );
    if (open && !open.contains(document.activeElement)) open.focus();
  }, [panel]);

  const choose = (next: string | null) => {
    setShownPlace(undefined);
    onVersion(next);
  };
  const openPage = (more: { expanded?: boolean; choose?: boolean }) =>
    page?.({
      id,
      version: version ?? null,
      entry: place.current,
      ...more,
    });
  const discussion = useArtifactDiscussions({
    view: shown ?? null,
    member,
    cover: cover.value?.thumbnail ?? null,
    open: panel === "discussion",
    narrow: true,
    compact: true,
    returns: false,
    onOpenChange: (open) => {
      if (open) setPanel("discussion");
      // Uncovered at once, so the button under the panel can take focus back.
      else
        flushSync(() => setPanel((now) => (now === "discussion" ? null : now)));
    },
    onOpenVersion: (artifactId, versionId) => {
      if (artifactId !== id) page?.({ id: artifactId, version: versionId });
      else if (shown)
        choose(followsCurrent(shown, versionId) ? null : versionId);
    },
    onReviewDraft: () => openPage({ choose: true }),
    onShowPlace: (spot) => {
      if (!shown) return;
      // Another version may have another primary File, so there the name is kept.
      const primary =
        spot.versionId === shown.version_id &&
        shown.files.find((each) => each.primary)?.name;
      if (spot.versionId !== shown.version_id)
        onVersion(
          followsCurrent(shown, spot.versionId) ? null : spot.versionId,
        );
      setMember(spot.member === primary ? null : spot.member);
      const { place } = spot;
      setShownPlace(
        place && ((last) => ({ ...place, turn: (last?.turn ?? 0) + 1 })),
      );
    },
  });
  const missingFiles = useFetchMissing();

  const name = shown?.title;
  useEffect(() => {
    if (name && name !== title) onUpdateTitle?.(name);
  }, [name, title, onUpdateTitle]);

  if (!shown)
    return view.failure ? (
      <FailureState failure={view.failure} onRetry={() => void view.retry()} />
    ) : (
      <PreviewLoading />
    );

  const file = shown.files.find(
    (each) => each.name === member && !each.primary,
  );
  return (
    <section ref={section} className="artifact-tab" aria-label={shown.title}>
      <div className="artifact-tab-under" inert={panel !== null}>
        <div className="artifact-tab-bar">
          <DesktopIcon name={typeIcons[shown.artifact_type]} />
          <span className="artifact-tab-title truncate">{shown.title}</span>
          <VersionMenu view={shown} onVersion={choose} />
          <span className="artifact-tab-space" />
          <span className="artifact-tab-actions">
            {page && (
              <IconButton
                label="Expand Artifact"
                size="icon-compact"
                onClick={() => openPage({ expanded: true })}
              >
                <DesktopIcon name="Maximize2" />
              </IconButton>
            )}
            {discussion.button}
            <IconButton
              ref={detailsButton}
              label="Artifact details"
              size="icon-compact"
              aria-pressed={panel === "details"}
              onClick={() => setPanel(panel === "details" ? null : "details")}
            >
              <DesktopIcon name="PanelRight" />
            </IconButton>
          </span>
        </div>
        {view.failure && <RefreshFailed onRetry={() => void view.retry()} />}
        {missingFiles.failure && (
          <FailureAlert
            size="compact"
            failure={missingFiles.failure}
            onRetry={missingFiles.again}
          />
        )}
        <EarlierVersion
          view={shown}
          narrow={false}
          historyOpen={false}
          onVersion={choose}
          onDialog={() => openPage({ choose: true })}
          onChoose={page ? () => openPage({ choose: true }) : undefined}
        />
        <PreviewDiscussionContext.Provider value={discussion.preview}>
          <div className="artifact-tab-stage">
            {file ? (
              <MemberFile
                view={shown}
                file={file}
                onBack={() => setMember(null)}
              />
            ) : (
              <ArtifactStage
                view={shown}
                expanded={false}
                entry={shownPlace}
                onPlace={(at) => {
                  place.current = at;
                }}
              />
            )}
          </div>
        </PreviewDiscussionContext.Provider>
      </div>
      {discussion.panel}
      {panel === "details" && (
        <ArtifactDetails
          view={shown}
          cover={cover.value?.thumbnail ?? null}
          member={member}
          knownTags={[]}
          retrying={missingFiles.retrying}
          links={{
            ticket: (reference) => ticket?.(reference),
            plan: (planId) => plan?.(planId),
            document: (documentId) => openDocument?.(documentId),
          }}
          onKeepOpen={() => {}}
          onMember={setMember}
          onVersion={choose}
          onHistory={() => openPage({ choose: true })}
          onRetry={() => missingFiles.fetch(shown)}
          narrow
          onClose={() => {
            flushSync(() => setPanel(null));
            detailsButton.current?.focus();
          }}
        />
      )}
    </section>
  );
}
