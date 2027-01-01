/**
 * Discussions on an Artifact: the viewer's button, the panel in the details' place and the
 * pins on the version on screen. A pin names one exact version, member and place; moving
 * it is the person's own relocation, and writing a comment starts no Chat.
 */
import { useCallback, useContext, useEffect, useRef, useState } from "react";
import { useOutOfSight } from "@/lib/back-layers";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import { DiscussionPanel } from "@/features/discussions/DiscussionPanel";
import type { Quote } from "@/features/discussions/PanelShell";
import { formatTime } from "@/features/discussions/media-time";
import { placeName } from "@/features/discussions/place-words";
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
import type {
  ArtifactFeedback,
  FeedbackSubject,
} from "@/lib/api/artifact-feedback";
import type { ArtifactView } from "@/lib/api/artifacts";
import {
  discussions,
  type Discussion,
  type DiscussionPage,
  type FileLocator,
} from "@/lib/api/discussions";
import { ArtifactThumb, type ThumbSource } from "../ArtifactThumb";
import type {
  Answerer,
  AtWork,
  PlaceMarks,
  PreviewDiscussion,
  PreviewFacts,
} from "../preview-discussion";
import type { ArtifactSpotTarget } from "../use-shown-place";
import type { ViewerPlace } from "../viewer-place";
import { ArtifactDiscussionList } from "./ArtifactDiscussionList";
import { ArtifactThread } from "./ArtifactThread";
import {
  placeHeading,
  placeIdentity,
  placeQuote,
  placesOf,
  placeSource,
} from "./place-label";
import { SendToChatDialog } from "./SendToChatDialog";
import { useAsking } from "./use-asking";
import { useDesignRequests } from "./design-states";
import { placeOn, useMoves } from "../design/changes/pin-moves";
import { DesignTalk } from "../design/talk/DesignTalk";
import { useOpenCount } from "../design/talk/use-open-count";
import {
  spokenQuestion,
  useDesignQuestions,
} from "../design/questions/use-questions";
import type { TalkChange, TalkPin } from "@/lib/api/design-conversation";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import { useWaiting } from "../design/comments/use-waiting";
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

const NOBODY: AtWork = new Map();

export function viewerPlaceOf(locator: FileLocator): ViewerPlace | undefined {
  if (locator.kind === "design")
    return {
      kind: "screen",
      id: locator.state ?? locator.screen,
      ...(locator.flow && { flow: locator.flow }),
      focus: true,
    };
  if (locator.kind === "slide")
    return { kind: "slide", number: locator.number, id: locator.id };
  if (locator.kind === "cells")
    return { kind: "range", sheet: locator.sheet, range: locator.range };
  return undefined;
}

export function useArtifactDiscussions({
  view,
  member,
  open,
  onOpenChange,
  onShowPlace,
  onOpenVersion = () => {},
  onReviewDraft = () => {},
  cover = null,
  narrow: oneAtATime = false,
  timeLine = false,
  tab,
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
  /** The panel covers the preview, so a place is picked with it away. */
  narrow?: boolean;
  /** The person opened the time line of a Design. */
  timeLine?: boolean;
  /** Set in a tab, which can be kept mounted out of view. The panel covers its preview,
      the button is an icon, and the way back from a Chat is left to the page. */
  tab?: {
    active: boolean;
    beside?: boolean;
    onReviewSave?: (() => void) | undefined;
  };
}) {
  const narrow = oneAtATime || (tab !== undefined && !tab.beside);
  const returns = tab === undefined;
  const active = tab?.active ?? true;
  const openTicket = useContext(TicketNavigation);
  const artifactId = view?.id ?? null;
  const versionId = view?.version_id ?? "";
  // A name kept from another version may not be in this one, which shows its primary.
  const shownMember =
    (
      view?.files.find((file) => file.name === member) ??
      view?.files.find((file) => file.primary)
    )?.name ?? "";
  const [facts, setFacts] = useState<PreviewFacts | null>(null);
  const known = facts?.member === shownMember ? facts : null;
  const picture = known?.picture ?? false;
  const places = known?.places ?? null;
  const exact = known?.exact;
  // The place of the list that a pin led to.
  const [spot, setSpot] = useState<string | null>(null);
  // The discussion waiting for a new place, picked on the version on screen.
  // `on` is what was on screen when a narrow window hid the panel to show it.
  const [relocation, setRelocation] = useState<{
    artifactId: string | null;
    id: string;
    on: string | null;
  } | null>(null);
  const relocating = relocation?.id ?? null;
  const endRelocation = () => setRelocation(null);
  const shown = view ? `${artifactId}/${versionId}/${shownMember}` : "";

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
  // A Design's Discussion is one conversation, and leads to places on its canvas.
  const asTalk = view?.artifact_type === "design";
  const move = (id: string, locator: FileLocator) => {
    const to = at(locator);
    endRelocation();
    // A Design's comment is moved on its canvas, which stays as it is.
    if (!asTalk) found.setOpen(true);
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
      shown,
      reloadKey: versionId,
      load: loadAll,
      quotedFrom: "About this Artifact",
      wholeLabel: view ? `${view.title} · v${view.number}` : "Whole File",
      quoteFor: (locator) =>
        view
          ? {
              label: placeSource(view.title, view.number, locator),
              ...placeQuote(locator),
            }
          : undefined,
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
      onPickCancel: endRelocation,
      onShow: () => {
        if (narrow) found.close();
      },
      references: view?.links ?? [],
      marksTimes: true,
      keepsView: true,
      returns,
      numberOf,
    },
    picture,
    places,
    control: { open, setOpen: onOpenChange },
  });
  const { items, list, preview, toggle } = found;
  // A place is only for the discussion that says it is waiting for one. Leaving its
  // thread ends that, so the next place picked never moves an old comment.
  if (
    relocation &&
    (relocation.artifactId !== artifactId ||
      // A Design's is picked on the canvas, whatever the panel shows.
      (!asTalk &&
        (open ? found.view !== relocation.id : relocation.on !== shown)))
  )
    setRelocation(null);
  // The other viewers end their own picking on Escape.
  const cancelable = relocating !== null && active && exact !== undefined;
  const unseen = useOutOfSight();
  useEffect(() => {
    if (!cancelable || unseen) return;
    const cancel = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // One pressed in a menu, a dialog or the Chat beside it is theirs.
      const from = event.target instanceof Element ? event.target : null;
      if (
        from !== document.body &&
        !from?.closest(".artifacts-page, .artifact-tab")
      )
        return;
      event.preventDefault();
      event.stopPropagation();
      setRelocation(null);
    };
    window.addEventListener("keydown", cancel, true);
    return () => window.removeEventListener("keydown", cancel, true);
  }, [cancelable, unseen]);
  const asking = useAsking(artifactId, open);
  // A Design's comments are numbered by the Workspace, here as on its canvas.
  const { numbers } = useWaiting(exact === "design" ? artifactId : null);
  // What the open Send to Chat dialog is about.
  const [sending, setSending] = useState<FeedbackSubject | null>(null);

  // Coming back from the Chat: the version and File the pin is on are shown.
  const back = useReturnedDiscussion(returns ? artifactId : null);
  const goal = items.find((item) => item.id === back)?.file?.pinned;
  const goalVersion = goal?.artifact?.version_id;
  const goalMember = goal?.artifact?.member;
  useEffect(() => {
    if (!goalVersion || goalMember === undefined) return;
    onShowPlace({
      versionId: goalVersion,
      member: goalMember,
      place: viewerPlaceOf(goal!.locator),
    });
    returned();
    // Once for each way back; `onShowPlace` is made anew on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [back, goalVersion, goalMember]);

  const questions = useDesignQuestions(asTalk ? artifactId : null);
  const { found: requests } = useDesignRequests(
    asTalk ? artifactId : null,
    active,
  );
  // Older Sends may have saved an anchor for words typed into the field.
  const askedIds = new Set(questions.map((question) => question.discussion_id));
  const typedIds = new Set(
    (requests?.requests ?? []).flatMap((request) =>
      request.ask
        ? request.comments
            .map((comment) => comment.discussion_id)
            .filter((id) => !askedIds.has(id))
        : [],
    ),
  );
  const groups = placesOf(items);
  const pinGroups = typedIds.size
    ? placesOf(items.filter((item) => !typedIds.has(item.id)))
    : groups;
  const pinned = pinGroups.flatMap((group) => {
    const shown = group.open.filter(onScreen);
    return shown.length
      ? [{ group, first: shown[0]!, count: shown.length, shown }]
      : [];
  });
  // Open comments of earlier versions, which the Design may find a home for on this one.
  const older =
    exact === "design"
      ? pinGroups.flatMap((group) => {
          const earlier = group.open.filter((item) => {
            const file = item.file;
            const spot = file?.pinned.artifact;
            return (
              !!file?.reviewed_available &&
              file.pinned.locator.kind === "design" &&
              spot?.member === shownMember &&
              !!file.version_number &&
              file.version_number < (view?.number ?? 0)
            );
          });
          const first = earlier[0];
          return first
            ? [
                {
                  id: first.id,
                  number: group.number,
                  locator: first.file!.pinned.locator,
                  count: earlier.length,
                  ids: earlier.map((item) => item.id),
                  items: earlier.map((item) => ({
                    id: item.id,
                    words: item.first_entry?.body ?? "",
                  })),
                  current: false,
                  versionId: first.file!.pinned.artifact!.version_id,
                  versionNumber: first.file!.version_number!,
                },
              ]
            : [];
        })
      : [];
  // The list, not one thread, is what the panel shows.
  const listed = found.view === null && items.length > 1;
  const current = spot ?? pinned[0]?.group.key;
  const marks: PlaceMarks | undefined = exact && {
    pins: pinned.map(({ group, first, count, shown }) => ({
      id: first.id,
      number: group.number,
      locator: first.file!.pinned.locator,
      items: shown.map((each) => ({
        id: each.id,
        words: each.first_entry?.body ?? "",
      })),
      count,
      current: open && listed && group.key === current,
    })),
    older,
    open: (id) => {
      const moved = older.find((each) => each.id === id);
      if (moved) {
        found.setOpen(true);
        found.setView(moved.count > 1 ? null : id);
        return;
      }
      const hit = pinned.find((each) => each.first.id === id);
      if (!hit) return;
      found.setOpen(true);
      setSpot(hit.group.key);
      found.setView(hit.count > 1 ? null : id);
    },
    pick: (locator) => {
      if (asTalk && relocating) {
        move(relocating, locator);
        return;
      }
      // A slide or range already discussed is opened again; a Design spot takes another.
      const identity = JSON.stringify(placeIdentity(locator));
      const there =
        !relocating &&
        locator.kind !== "design" &&
        items.find(
          (item) =>
            !item.resolved_at &&
            onScreen(item) &&
            JSON.stringify(placeIdentity(item.file?.pinned.locator)) ===
              identity,
        );
      found.setOpen(true);
      if (there) found.setView(there.id);
      else found.setDrafted(locator);
    },
    relocating: relocating !== null,
    cancel: endRelocation,
  };

  const quoteOf = (item: Discussion): Quote => {
    const file = item.file;
    const at = file?.pinned.artifact;
    if (!view || !file || !at) return { label: "Discussion" };
    const { locator } = file.pinned;
    const place = viewerPlaceOf(locator);
    const here = onScreen(item);
    return {
      ...(here &&
        place && {
          showLabel: "Show place",
          onShow: () => {
            if (narrow) found.close();
            onShowPlace({ versionId, member: at.member, place });
          },
        }),
      ...(here &&
        ["time", "pdf_region", "html_passage"].includes(locator.kind) && {
          showLabel:
            locator.kind === "time"
              ? `Play ${formatTime(locator)}`
              : "Show place",
          onShow: () => preview.showPlace(item),
        }),
      label: placeSource(
        view.title,
        file.version_number,
        locator,
        at.member !== view.files.find((each) => each.primary)?.name &&
          at.member,
      ),
      ...placeQuote(locator),
      ...(locator.kind === "image_region" && {
        text: `Region ${numberOf(item, items)}`,
      }),
      lost: !file.reviewed_available,
    };
  };

  useMoves();
  const canPick = picture || places !== null || exact !== undefined;
  const relocate = (item: Discussion) => {
    const away = narrow && canPick;
    setRelocation({ artifactId, id: item.id, on: away ? shown : null });
    found.setView(item.id);
    if (away) found.setOpen(false);
    if (picture) found.setPicking(true);
    else if (places === "pdf" || places === "html") preview.startPicking();
  };
  const issueOf = (item: Discussion): PinnedIssue | null => {
    const file = item.file;
    const at = file?.pinned.artifact;
    if (!view || !file || !at) return null;
    const moving = relocating === item.id;
    // A comment on a whole File of this version has no pin to miss.
    const whole =
      file.reviewed_available &&
      at.version_id === versionId &&
      file.pinned.locator.kind === "whole";
    // Its part was found on this version, so its pin stands there.
    const here = !!placeOn(versionId, item.id);
    if ((onScreen(item) || whole || here) && !moving) return null;
    const number = file.version_number;
    const available = file.reviewed_available;
    const elsewhere = at.version_id !== versionId;
    const drafted = found.drafted;
    return {
      icon: available ? "Info" : undefined,
      title: !available
        ? "Not available on this computer"
        : moving
          ? "Choose a new location"
          : elsewhere
            ? `Pinned to v${number}`
            : `Pinned to ${at.member}`,
      text: !available
        ? "The original location is saved."
        : moving
          ? places === "media"
            ? "Pick a time, then move the comment there."
            : canPick
              ? "Select a spot on this version. Esc cancels."
              : "Nothing in this File can be picked. The comment can move to the whole File."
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
                variant="edge"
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
            variant="edge"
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
              endRelocation();
              found.setPicking(false);
              preview.stopPicking();
            }}
          >
            Cancel
          </Button>
        </>
      ) : (
        <>
          {number && (elsewhere || at.member !== shownMember) && (
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() =>
                onShowPlace({
                  versionId: at.version_id,
                  member: at.member,
                  place: viewerPlaceOf(file.pinned.locator),
                })
              }
            >
              Open original
            </Button>
          )}
          {elsewhere && (
            <Button
              type="button"
              variant="edge"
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
                place: viewerPlaceOf(file.original.locator),
              })
            }
          >
            Original location · v{file.original_version_number}
            {file.original.locator.kind !== "whole" &&
              ` · ${placeName(file.original.locator)}`}
          </Button>
        )}
        {preview.status}
      </div>
    );
  };

  // While the Discussion is closed, its button says that an Agent asks you.
  const asks = open ? null : spokenQuestion(questions, null);
  // A Design's button and its Discussion say the same number.
  const openCount = useOpenCount(
    asTalk ? view.id : null,
    list.reloadKey,
    items.filter((item) => !item.resolved_at).length,
  );
  const buttonLabel = [
    "Discussion",
    openCount ? `${openCount} open` : null,
    asks ? `${asks.asked_by} asks you` : null,
  ]
    .filter(Boolean)
    .join(", ");
  const dot = asks && (
    <span className="talk-asks">
      <StatusDot tone="attention" />
    </span>
  );
  const toggleProps = {
    ref: toggle,
    type: "button" as const,
    "aria-pressed": open,
    "data-artifact-discussion": true,
    "data-asks": asks ? true : undefined,
    onClick: found.toggleOpen,
  };
  const button =
    view &&
    (tab ? (
      <IconButton label={buttonLabel} size="icon-compact" {...toggleProps}>
        <DesktopIcon name="MessagesSquare" />
        {dot}
      </IconButton>
    ) : (
      <Button
        variant="ghost"
        size="control"
        aria-label={buttonLabel}
        {...toggleProps}
      >
        <DesktopIcon name="MessagesSquare" />
        <span className="artifact-bar-word">Discussion</span>
        {openCount > 0 && <span className="ui-count">{openCount}</span>}
        {dot}
      </Button>
    ));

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
        onClick={() => setSending({ discussionId: id })}
      >
        <DesktopIcon name="Send" size={13} />
        Send to Chat…
      </Button>
    </div>
  );
  const dialog = view && sending && (
    <SendToChatDialog
      subject={sending}
      originChatId={view.chat?.chat_id ?? null}
      cover={thumbnailOf}
      onClose={() => setSending(null)}
    />
  );

  // Where the panel covers the preview, it steps aside while a place is picked.
  const aside = narrow && (found.picking || preview.picking);
  // An earlier version of a Design takes no words.
  const closed =
    view?.artifact_type === "design" &&
    !view.unresolved &&
    view.version_id !== view.current_version_id;
  // A tab has no composer here. Its time line already names the version
  // and takes the person back to current when Discussion closes.
  const oldRow = !tab && closed && view && (
    <div className="artifact-discussion-old">
      <span>You are looking at v{view.number}.</span>
      <Button
        type="button"
        variant="edge"
        size="compact"
        onClick={() => onOpenVersion(view.id, view.current_version_id)}
      >
        Back to v{view.current_number}
      </Button>
    </div>
  );

  const { requestChat } = useContext(ChatFeatureContext);
  const [fieldPlace, setFieldPlace] = useState<HTMLElement | null>(null);
  const [ask, setAsk] = useState<NonNullable<PreviewDiscussion["ask"]> | null>(
    null,
  );
  const askCount = useRef(0);
  // Once opened it is forgotten: a canvas drawn again does not open it twice.
  const asked = useCallback(() => setAsk(null), []);
  const [onCanvas, setOnCanvas] = useState<string | null>(null);
  const [atWork, setAtWork] = useState<AtWork>(NOBODY);
  const answerer = useRef<Answerer>(null);
  const setAnswerer = useCallback((next: Answerer | null) => {
    answerer.current = next;
  }, []);
  const showAt = (toVersion: string, place: ViewerPlace | undefined) => {
    if (!view) return;
    if (narrow) found.close();
    onShowPlace({
      versionId: toVersion,
      member: view.files.find((file) => file.primary)?.name ?? shownMember,
      place,
    });
  };
  /**
   * Opens a comment where its part is: on the version looked at, else on the newest,
   * and only a comment that stayed behind on the version it was made on.
   */
  const lead = (
    id: string,
    made: { versionId: string; locator: FileLocator },
    on: string,
  ) => {
    const there =
      on === made.versionId ? made.locator : (placeOn(on, id) ?? undefined);
    showAt(on, viewerPlaceOf(there ?? made.locator));
    setAsk({ id, n: ++askCount.current, at: { on, ...made } });
  };
  const goTo = (pin: TalkPin) => {
    const spot = pin.pinned?.artifact;
    const locator = pin.pinned?.locator;
    if (spot && locator)
      lead(
        pin.discussion_id,
        { versionId: spot.version_id, locator },
        versionId,
      );
  };
  const onMissing = (n: number) => {
    if (!view || ask?.n !== n || !ask.at) return;
    const { on, versionId: made, locator } = ask.at;
    const newest = view.current_version_id;
    lead(
      ask.id,
      { versionId: made, locator },
      on !== newest && placeOn(newest, ask.id) !== null ? newest : made,
    );
  };
  const showOriginal = (id: string) => {
    const file = items.find((each) => each.id === id)?.file;
    const spot = file?.pinned.artifact;
    if (!file || !spot) return;
    showAt(spot.version_id, viewerPlaceOf(file.pinned.locator));
    setAsk({ id, n: ++askCount.current });
  };
  const moveTo =
    asTalk && view && !view.unresolved
      ? {
          number: view.current_number,
          run: (id: string) => {
            setRelocation({ artifactId, id, on: null });
            if (narrow) found.close();
            if (view.version_id !== view.current_version_id)
              onOpenVersion(view.id, view.current_version_id);
          },
        }
      : undefined;
  /** For a comment whose part is not on the newest version. */
  const moveOf = (pin: TalkPin) => {
    const spot = pin.pinned?.artifact;
    if (!moveTo || !view || !spot || pin.resolved || !pin.shared) return;
    if (spot.version_id === view.current_version_id) return;
    if (placeOn(view.current_version_id, pin.discussion_id) !== null) return;
    return {
      label: `Move to v${moveTo.number}…`,
      run: () => moveTo.run(pin.discussion_id),
    };
  };
  const talk = view && (
    <DesignTalk
      artifactId={view.id}
      versionId={view.version_id}
      current={onCanvas}
      open={openCount}
      looking={closed || timeLine}
      changed={list.reloadKey}
      onClose={() => {
        const field = fieldPlace?.querySelector("textarea");
        if (field && !field.disabled) {
          field.focus({ preventScroll: true });
          found.hide();
        } else {
          found.close();
        }
      }}
      showVersion={(toVersion) => {
        if (narrow) found.close();
        onOpenVersion(view.id, toVersion);
      }}
      goTo={goTo}
      showScreen={(screen) =>
        showAt(view.version_id, { kind: "screen", id: screen, focus: true })
      }
      moveOf={moveOf}
      showChange={(change: TalkChange, screen: string) =>
        showAt(change.version_id, { kind: "screen", id: screen, focus: true })
      }
      openChat={(chatId, messageId) =>
        requestChat({
          kind: "open",
          chatId,
          retention: "active",
          ...(messageId && { messageId }),
        })
      }
      resolve={(id, resolved) =>
        void list.write(
          JSON.stringify(["resolve", id, resolved]),
          resolved ? "resolve the comment" : "reopen the comment",
          (requestId) => discussions.setResolved(id, resolved, requestId),
        )
      }
      onReviewSave={tab?.onReviewSave}
      doing={(chatId) => atWork.get(chatId)}
      answer={
        closed
          ? undefined
          : async (question, words) =>
              (await answerer.current?.(question, words)) ?? false
      }
      numberOf={(id) => numbers.get(id)}
      footer={
        <>
          {oldRow}
          <div className="design-field" ref={setFieldPlace} />
        </>
      }
    />
  );

  const panel =
    view && open && !aside && asTalk ? (
      talk
    ) : view && open && !aside ? (
      <DiscussionPanel
        className="artifact-discussions"
        active={active}
        takesFocus={narrow}
        groups={[{ label: "On the Artifact", items }]}
        words={placeHeading}
        view={found.view}
        onView={(next) => {
          endRelocation();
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
              current={listed ? current : undefined}
              onOpen={(id) => {
                found.setView(id);
                const file = items.find((item) => item.id === id)?.file;
                const at = file?.pinned.artifact;
                const place = file && viewerPlaceOf(file.pinned.locator);
                // A deck or workbook goes to the place; a Design keeps its view.
                if (
                  at?.version_id === versionId &&
                  place &&
                  place.kind !== "screen"
                )
                  onShowPlace({ versionId, member: at.member, place });
              }}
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
            references={view.links}
          />
        )}
      />
    ) : null;

  return {
    button,
    panel,
    /** Send to Chat, over whichever panel opened it. */
    dialog,
    /** Puts the whole version on screen into a Chat draft. */
    sendVersion: () => {
      if (view) setSending({ artifactId: view.id, versionId: view.version_id });
    },
    /** The panel is open but out of the way, so the preview must take input. */
    aside,
    /** For the preview of the File on screen. */
    preview: {
      onFacts: setFacts,
      fieldPlace,
      coversCanvas: narrow,
      ask,
      onAsked: asked,
      onMissing,
      onCurrent: setOnCanvas,
      onDoing: setAtWork,
      setAnswerer,
      showOriginal,
      moveTo,
      overlay: found.overlay,
      pin: picture
        ? {
            picking: found.picking,
            toggle: () => found.setPicking(!found.picking),
          }
        : undefined,
      pdf: preview.pdf,
      html: preview.html,
      media: preview.media,
      markTime: (span) => {
        found.setOpen(true);
        found.setDrafted({ kind: "time", ...span });
      },
      marks,
    } satisfies PreviewDiscussion,
    hide: found.hide,
  };
}
