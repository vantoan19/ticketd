/**
 * Discussions on an Artifact: the viewer's button, the panel in the details' place and the
 * pins on the version on screen. A pin names one exact version, member and place; moving
 * it is the person's own relocation, and writing a comment starts no Chat.
 */
import { useContext, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DiscussionPanel } from "@/features/discussions/DiscussionPanel";
import type { Quote } from "@/features/discussions/PanelShell";
import { placeName, placeWords } from "@/features/discussions/place-words";
import {
  returned,
  useReturnedDiscussion,
} from "@/features/discussions/return-to";
import type { PinnedIssue } from "@/features/discussions/Thread";
import {
  usePlaceDiscussions,
  WHOLE,
} from "@/features/discussions/use-place-discussions";
import { TicketNavigation } from "@/features/tickets/navigation";
import type { ArtifactFeedback } from "@/lib/api/artifact-feedback";
import type { ArtifactView } from "@/lib/api/artifacts";
import {
  discussions,
  type Discussion,
  type DiscussionPage,
  type FileLocator,
} from "@/lib/api/discussions";
import { ArtifactThumb, type ThumbSource } from "../ArtifactThumb";
import type { PreviewDiscussion, PreviewFacts } from "../preview-discussion";
import { ArtifactDiscussionList } from "./ArtifactDiscussionList";
import { ArtifactThread } from "./ArtifactThread";
import { placeHeading, placesOf } from "./place-label";
import { SendToChatDialog } from "./SendToChatDialog";
import { useAsking } from "./use-asking";
import "./discussion.css";

/** Open and resolved are counted apart, so every page of both is read. */
async function loadAll(artifactId: string): Promise<DiscussionPage> {
  const source = { kind: "artifact" as const, id: artifactId };
  const all: Discussion[] = [];
  let offset = 0;
  for (;;) {
    const page = await discussions.list(source, true, offset);
    all.push(...page.discussions);
    if (page.next_offset === null)
      return { discussions: all, next_offset: null };
    offset = page.next_offset;
  }
}

/** The number of the place a discussion is at, as its pin and heading show it. */
function numberOf(item: Discussion, items: Discussion[]) {
  const place = placesOf(items).find((each) =>
    [...each.open, ...each.resolved].some((one) => one.id === item.id),
  );
  return place?.number ?? 1;
}

/** A place in one version of the Artifact, to go and look at. */
export type ArtifactSpotTarget = { versionId: string; member: string };

export function useArtifactDiscussions({
  view,
  member,
  open,
  onOpenChange,
  onShowPlace,
  onOpenVersion = () => {},
  onReviewDraft = () => {},
  cover = null,
}: {
  /** Null while no Artifact is open. */
  view: ArtifactView | null;
  /** The File shown, by name; null for the primary one. */
  member: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Shows the version and File a pin is on. */
  onShowPlace: (spot: ArtifactSpotTarget) => void;
  onOpenVersion?: (artifactId: string, versionId: string) => void;
  onReviewDraft?: (draftId: string) => void;
  /** The library's picture of the Artifact on screen. */
  cover?: ThumbSource;
}) {
  const openTicket = useContext(TicketNavigation);
  const artifactId = view?.id ?? null;
  const versionId = view?.version_id ?? "";
  const shownMember =
    member ?? view?.files.find((file) => file.primary)?.name ?? "";
  const [facts, setFacts] = useState<PreviewFacts | null>(null);
  const known = facts?.member === shownMember ? facts : null;
  const picture = known?.picture ?? false;
  const places = known?.places ?? null;
  // The discussion waiting for a new place, picked on the version on screen.
  const [relocating, setRelocating] = useState<string | null>(null);

  const at = (locator: FileLocator) => ({
    versionId,
    member: shownMember,
    locator,
  });
  const onScreen = (item: Discussion) => {
    const spot = item.file?.pinned.artifact;
    return (
      !!item.file?.reviewed_available &&
      spot?.version_id === versionId &&
      spot.member === shownMember
    );
  };
  const move = (id: string, locator: FileLocator) => {
    const to = at(locator);
    setRelocating(null);
    void found.list.write(
      JSON.stringify(["relocate", id, to]),
      "move the comment",
      (requestId) => discussions.relocateArtifact(id, to, requestId),
    );
  };
  const found = usePlaceDiscussions({
    subject: {
      sourceId: artifactId,
      keptKey: `artifact:${artifactId}`,
      shown: view ? `${artifactId}/${versionId}/${shownMember}` : "",
      reloadKey: versionId,
      load: loadAll,
      quotedFrom: "About this Artifact",
      wholeLabel: view ? `${view.title} · v${view.number}` : "Whole File",
      start: (locator, words, requestId) =>
        discussions.startArtifact(artifactId!, at(locator), words, requestId),
      askAbout: (locator) => ({
        discussionId: null,
        documentId: null,
        selection: null,
        ...(artifactId && { artifact: { artifactId, ...at(locator) } }),
      }),
      onScreen,
      moved: (item) => item.id === relocating,
      takePlace: (locator) => {
        // Only a place picked for it on the preview; a time is confirmed by its button.
        if (!relocating || locator.kind === "time") return false;
        move(relocating, locator);
        return true;
      },
      onPickCancel: () => setRelocating(null),
      keepsView: true,
      numberOf,
    },
    picture,
    places,
    control: { open, setOpen: onOpenChange },
  });
  const { items, list, preview, toggle } = found;
  const asking = useAsking(artifactId, open);
  // The discussion whose Send to Chat dialog is open.
  const [sending, setSending] = useState<string | null>(null);

  // Coming back from the Chat: the version and File the pin is on are shown.
  const back = useReturnedDiscussion(artifactId);
  const goal = items.find((item) => item.id === back)?.file?.pinned.artifact;
  const goalVersion = goal?.version_id;
  const goalMember = goal?.member;
  useEffect(() => {
    if (!goalVersion || goalMember === undefined) return;
    onShowPlace({ versionId: goalVersion, member: goalMember });
    returned();
    // Once for each way back; `onShowPlace` is made anew on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [back, goalVersion, goalMember]);

  const quoteOf = (item: Discussion): Quote => {
    const file = item.file;
    const spot = file?.pinned.artifact;
    if (!view || !file || !spot) return { label: "Discussion" };
    const number = file.version_number;
    const label = [
      view.title,
      number && `v${number}`,
      spot.member !== view.files.find((each) => each.primary)?.name &&
        spot.member,
    ]
      .filter(Boolean)
      .join(" · ");
    const { locator } = file.pinned;
    return {
      label,
      text:
        locator.kind === "whole"
          ? undefined
          : locator.kind === "image_region"
            ? `Region ${numberOf(item, items)}`
            : placeWords(locator) || placeHeading(item),
      lost: !file.reviewed_available,
    };
  };

  const relocate = (item: Discussion) => {
    if (picture) {
      setRelocating(item.id);
      found.setPicking(true);
    } else if (places === "pdf" || places === "html") {
      setRelocating(item.id);
      preview.startPicking();
    } else if (places === "media") setRelocating(item.id);
    else move(item.id, WHOLE);
  };
  const issueOf = (item: Discussion): PinnedIssue | null => {
    const file = item.file;
    const spot = file?.pinned.artifact;
    if (!view || !file || !spot) return null;
    const moving = relocating === item.id;
    // A comment on a whole File of this version has no pin to miss.
    const whole =
      file.reviewed_available &&
      spot.version_id === versionId &&
      file.pinned.locator.kind === "whole";
    if ((onScreen(item) || whole) && !moving) return null;
    const number = file.version_number;
    const available = file.reviewed_available;
    const elsewhere = spot.version_id !== versionId;
    const drafted = found.drafted;
    return {
      icon: available ? "Info" : undefined,
      title: !available
        ? "Not available on this computer"
        : moving
          ? "Choose a new location"
          : elsewhere
            ? `Pinned to v${number}`
            : `Pinned to ${spot.member}`,
      text: !available
        ? "The original location is saved."
        : moving
          ? places === "media"
            ? "Pick a time, then move the comment there."
            : "Select a spot on this version. Esc cancels."
          : elsewhere
            ? "The target changed. Open the original or link a new location on this version."
            : "Open the original to see the pin.",
      actions: moving ? (
        <>
          {places === "media" && (
            <>
              {preview.controls}
              <Button
                type="button"
                variant="paper"
                size="control"
                disabled={drafted?.kind !== "time"}
                onClick={() => drafted && move(item.id, drafted)}
              >
                Move to picked time
              </Button>
            </>
          )}
          <Button
            type="button"
            variant="paper"
            size="control"
            onClick={() => move(item.id, WHOLE)}
          >
            Move to whole File
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="control"
            onClick={() => {
              setRelocating(null);
              found.setPicking(false);
              preview.stopPicking();
            }}
          >
            Cancel
          </Button>
        </>
      ) : (
        <>
          {number && !onScreen(item) && (
            <Button
              type="button"
              variant="paper"
              size="control"
              onClick={() =>
                onShowPlace({
                  versionId: spot.version_id,
                  member: spot.member,
                })
              }
            >
              Open original
            </Button>
          )}
          {elsewhere && (
            <Button
              type="button"
              variant="paper"
              size="control"
              onClick={() => relocate(item)}
            >
              Relocate…
            </Button>
          )}
        </>
      ),
    };
  };
  const locationOf = (item: Discussion) => {
    const file = item.file;
    const first = file?.original.artifact;
    const moved =
      !!first &&
      JSON.stringify([first, file.original.locator]) !==
        JSON.stringify([file.pinned.artifact, file.pinned.locator]);
    return (
      <div className="document-discussions-target">
        {moved && file.original_version_number && (
          <Button
            type="button"
            variant="link"
            size="inline"
            onClick={() =>
              onShowPlace({
                versionId: first.version_id,
                member: first.member,
              })
            }
          >
            Original location · v{file.original_version_number}
            {file.original.locator.kind !== "whole" &&
              ` · ${placeName(file.original.locator)}`}
          </Button>
        )}
        {preview.reference(item)}
        {preview.status}
      </div>
    );
  };

  const button = view && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost"
      size="control"
      aria-pressed={open}
      data-artifact-discussion
      onClick={found.toggleOpen}
    >
      <DesktopIcon name="MessagesSquare" />
      Discussion
    </Button>
  );

  const thumbnailOf = (item: ArtifactFeedback) => (
    <ArtifactThumb
      type={item.artifact_type}
      primary={
        item.artifact_id === artifactId
          ? view?.files.find((file) => file.primary)?.filename
          : undefined
      }
      thumbnail={item.artifact_id === artifactId ? cover : null}
    />
  );
  const sendBar = (id: string) => (
    <div className="artifact-sharebar">
      <Button
        type="button"
        variant="ghost"
        size="control"
        onClick={() => setSending(id)}
      >
        <DesktopIcon name="Send" size={14} />
        Send to Chat…
      </Button>
    </div>
  );
  const dialog = view && sending && (
    <SendToChatDialog
      discussionId={sending}
      originChatId={view.chat?.chat_id ?? null}
      cover={thumbnailOf}
      onClose={() => setSending(null)}
    />
  );

  const panel = view && open && (
    <>
      {dialog}
      <DiscussionPanel
        className="artifact-discussions"
        groups={[{ label: "On the Artifact", items }]}
        words={placeHeading}
        view={found.view}
        onView={(next) => {
          setRelocating(null);
          found.setView(next);
        }}
        failure={list.failure}
        onRetry={list.reload}
        resolved={list.resolved}
        onResolved={list.setResolved}
        onClose={found.close}
        fresh={found.fresh}
        ownList={{
          body: (
            <ArtifactDiscussionList
              items={items}
              versionId={versionId}
              asking={asking}
              onOpen={found.setView}
            />
          ),
          footer: found.composer(null),
        }}
        thread={(item, chrome) => (
          <ArtifactThread
            view={view}
            onOpenVersion={onOpenVersion}
            onReviewDraft={onReviewDraft}
            discussion={item}
            chrome={chrome}
            readOnly={false}
            selection={null}
            canSelect={false}
            whole="File"
            quote={quoteOf(item)}
            location={locationOf(item)}
            issue={issueOf(item)}
            reloadKey={`${list.reloadKey}:${found.revision}`}
            write={list.write}
            onResolved={() => found.setView(item.id)}
            onSaved={list.reload}
            onOpenTicket={openTicket ?? undefined}
            aboveComposer={sendBar(item.id)}
          />
        )}
      />
    </>
  );

  return {
    button,
    panel,
    /** For the preview of the File on screen. */
    preview: {
      onFacts: setFacts,
      overlay: found.overlay,
      pdf: preview.pdf,
      html: preview.html,
      media: preview.media,
    } satisfies PreviewDiscussion,
    hide: found.hide,
  };
}
