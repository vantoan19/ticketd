/**
 * What every surface with pinned places shares: the list, the words and place being
 * written, pins on a preview, and coming back to a discussion. The surface says what
 * the places are in (a File, or one version of an Artifact) and draws its own panel.
 */
import { use, useEffect, useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Button } from "@/components/ui/button";
import {
  type Discussion,
  type DiscussionPage,
  type FileLocator,
} from "@/lib/api/discussions";
import { agentRequests, type AskTarget } from "@/lib/api/agent-requests";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import { useVisible } from "@/lib/workspace-reads";
import { AskComposer } from "./AskComposer";
import { type PanelView } from "./DiscussionPanel";
import { unlessSent, useKept } from "./kept";
import { NewDiscussion } from "./NewDiscussion";
import type { PanelChrome, Quote } from "./PanelShell";
import { PickHint } from "./PickHint";
import { placeName, placeWords } from "./place-words";
import { useReferences, withReferences, type Reference } from "./references";
import { RegionLayer, type Pin } from "./RegionLayer";
import { returned, useReturnedDiscussion } from "./return-to";
import { useDiscussionList } from "./use-discussion-list";
import { usePreviewPlaces, type PreviewPlaceKind } from "./use-preview-places";
import "./discussions.css";
import "./hosts.css";

export const WHOLE: FileLocator = { kind: "whole" };
const PICKED = new Set<FileLocator["kind"]>([
  "image_region",
  "pdf_region",
  "html_passage",
]);

export type PlaceSubject = {
  /** The record the discussions are on; null while there is none to discuss. */
  sourceId: string | null;
  /** Keeps the words and places written here apart from other records'. */
  keptKey: string;
  /** Names the bytes on screen, so a place is never carried to others. */
  shown: string;
  /** Changes when the record does, so pins are looked for again. */
  reloadKey: string;
  load: (
    sourceId: string,
    includeResolved: boolean,
    offset?: number,
  ) => Promise<DiscussionPage>;
  /** The heading over what the record itself adds to an Agent's context. */
  quotedFrom: string;
  /** What a comment on no place is on, such as "Whole File". */
  wholeLabel: string;
  start: (
    locator: FileLocator,
    words: string,
    requestId: string,
  ) => Promise<Discussion>;
  askAbout: (locator: FileLocator) => AskTarget;
  /** Whether the pin is in what is shown, and can be drawn there. */
  onScreen: (item: Discussion) => boolean;
  /** Whether the pin waits to be moved, so a new place is not for a new comment. */
  moved: (item: Discussion) => boolean;
  /** Takes a picked place for something else, such as moving a pin there. */
  takePlace?: (locator: FileLocator) => boolean;
  /** Keeps the discussion on screen when other bytes are shown. */
  keepsView?: boolean;
  /** The number a discussion's pin carries; its place in the list by default. */
  numberOf?: (item: Discussion, items: Discussion[]) => number;
  /** Told when picking a region is given up. */
  onPickCancel?: () => void;
  /** Told when the person asks to see a place, which the panel may cover. */
  onShow?: (() => void) | undefined;
  /** The player has its own button for marking a time. */
  marksTimes?: boolean | undefined;
  /** False where the way back from a Chat always leads elsewhere. */
  returns?: boolean;
  /** Quotes a place being written, where more than its own name belongs in it. */
  quoteFor?: (locator: FileLocator) => Quote | undefined;
  /** Records that can go with a message. Set beside an Artifact, whose box is smaller. */
  references?: Reference[] | undefined;
};

export function usePlaceDiscussions({
  subject,
  picture,
  places = null,
  control,
}: {
  subject: PlaceSubject;
  /** Where the surface itself keeps whether the panel is open. */
  control?: { open: boolean; setOpen: (open: boolean) => void };
  /** Whether a picture is showing, which is what can hold a region. */
  picture: boolean;
  /** Set when the preview on screen can hold regions, passages or times. */
  places?: PreviewPlaceKind | null | undefined;
}) {
  const { sourceId, shown, onScreen, moved, askAbout } = subject;
  const visible = useVisible();
  const [ownOpen, setOwnOpen] = useState(false);
  const open = control?.open ?? ownOpen;
  const setOpen = control?.setOpen ?? setOwnOpen;
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  // Skip subscribing while closed or hidden so live Chat streaming never redraws idle surfaces.
  const revision =
    sourceId && open && visible ? use(ChatFeatureContext).revision : 0;
  // Words typed about one File are never sent to another.
  const [draft, setDraft] = useKept(subject.keptKey, "");
  const extra = useReferences(subject.keptKey, subject.references);
  const back = useReturnedDiscussion(
    subject.returns === false ? null : sourceId,
  );
  const [picking, setPicking] = useState(false);
  // The picker goes away with the focus it had.
  const pickButton = useRef<HTMLButtonElement>(null);
  const wasPicking = useRef(false);
  useEffect(() => {
    if (
      wasPicking.current &&
      !picking &&
      document.activeElement === document.body
    )
      pickButton.current?.focus();
    wasPicking.current = picking;
  }, [picking]);
  const [view, setView] = useState<PanelView>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const list = useDiscussionList({
    sourceId,
    load: subject.load,
    reloadKey: subject.reloadKey,
    returning: back,
  });
  const { items, write } = list;
  // The discussion on screen, when one is: the panel picks the only one by itself.
  const current =
    items.find((item) => item.id === view) ??
    (view === null && items.length === 1 ? items[0] : undefined);
  const active = current?.id ?? null;
  // A place belongs to the bytes it was picked on. It is kept with the words, and
  // never moved to other bytes without the person saying so.
  const [place, setPlace] = useKept<{
    on: string;
    locator: FileLocator;
  } | null>(`place:${subject.keptKey}`, null);
  const stale = place !== null && place.on !== shown;
  const drafted = place && !stale ? place.locator : null;
  /** Set until the box for the words has taken the focus from the picker. */
  const toWords = useRef(false);
  const setDrafted = (locator: FileLocator | null) => {
    if (locator && subject.takePlace?.(locator)) return;
    setPlace(locator && { on: shown, locator });
    // A time is typed in the panel, so only a place picked on the preview moves on.
    // Removing one takes its button away, and the focus with it.
    const kind = (locator ?? drafted)?.kind;
    toWords.current = kind !== undefined && PICKED.has(kind);
    // A new place is for a new comment, unless a discussion is waiting to move there.
    if (locator && !(current && moved(current))) setView("new");
  };
  const region = drafted?.kind === "image_region" ? drafted : null;
  const [pickedOn, setPickedOn] = useState(shown);
  if (pickedOn !== shown) {
    setPickedOn(shown);
    setPicking(false);
    if (!subject.keepsView) setView(null);
  }

  // Coming back from the Chat: the panel opens at the pin it is about.
  if (back && !open) setOpen(true);
  if (back && view !== back) {
    setView(back);
    // The one asked for may be resolved.
    list.setResolved(true);
  }
  const found = items.some((item) => item.id === back);
  // A resolved discussion is not listed until asked for.
  const { loaded, resolved, setResolved } = list;
  if (back && loaded && !found && !resolved) setResolved(true);
  useEffect(() => {
    if (found) returned();
  }, [found]);

  const preview = usePreviewPlaces({
    draft: drafted?.kind === "image_region" ? null : drafted,
    marksTimes: subject.marksTimes,
    setDraft: setDrafted,
    kind: places,
    shown,
    items,
    onScreen,
    active,
    onActive: setView,
    numberOf: subject.numberOf,
    onPickCancel: subject.onPickCancel,
    onShow: subject.onShow,
    onPin: (id) => {
      setView(id);
      setOpen(true);
    },
  });
  // Coming back also scrolls there, once a preview that can is on screen.
  const [asked, setAsked] = useState<string | null>(null);
  const [returning, setReturning] = useState<string | null>(null);
  if (back !== asked) {
    setAsked(back);
    if (back) setReturning(back);
  }
  const goal = places && items.find((item) => item.id === returning);
  // Only once the reviewed bytes are the ones on screen.
  if (goal && onScreen(goal)) {
    setReturning(null);
    preview.show(goal);
  }
  const pins: Pin[] = items.flatMap((item, index) => {
    const locator = item.file?.pinned.locator;
    return locator?.kind === "image_region" &&
      !item.resolved_at &&
      onScreen(item)
      ? [
          {
            id: item.id,
            number: subject.numberOf?.(item, items) ?? index + 1,
            region: locator,
          },
        ]
      : [];
  });

  const endPicking = () => {
    setPicking(false);
    preview.stopPicking();
  };
  const written = (words: string, made: string | null) => {
    // Words typed since keep their place.
    if (!setDraft(unlessSent(words))) setPlace(null);
    extra.clear();
    // The picker would stay over a comment that is already sent.
    endPicking();
    setView(made);
  };
  const start = async () => {
    const words = draft.trim();
    if (!sourceId || !words || stale) return false;
    const locator = drafted ?? WHOLE;
    const body = withReferences(words, extra.chosen);
    let made: string | null = null;
    const saved = await write(
      JSON.stringify(["start", askAbout(locator), body]),
      "add the comment",
      async (requestId) => {
        made = (await subject.start(locator, body, requestId))?.id ?? null;
      },
    );
    if (saved) written(words, made);
    return saved;
  };
  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!sourceId || !words || stale) return false;
    const target = askAbout(drafted ?? WHOLE);
    const question = withReferences(words, extra.chosen);
    let made: string | null = null;
    const sent = await write(
      JSON.stringify(["ask", target, agentId, excluded, question]),
      "send to the Agent",
      async (requestId) => {
        const request = await agentRequests.send(target, {
          requestId,
          agentId,
          question,
          excluded,
        });
        made = request?.discussion_id ?? null;
      },
    );
    if (sent) written(words, made);
    return sent;
  };
  const hide = () => {
    setOpen(false);
    endPicking();
  };
  const close = () => {
    hide();
    toggle.current?.focus();
  };
  const toggleOpen = () => {
    setOpen(!open);
    setView(null);
    endPicking();
  };
  const pickRegion = picture && (
    <Button
      ref={pickButton}
      type="button"
      variant="edge"
      size="control"
      aria-pressed={picking}
      onClick={() => setPicking(!picking)}
    >
      <DesktopIcon name="MapPin" />
      {region ? "Pick another region" : "Pick a region"}
    </Button>
  );

  const composer = (contextSlot: HTMLElement | null) => (
    <AskComposer
      keptKey={subject.keptKey}
      target={askAbout(drafted ?? WHOLE)}
      blocked={stale}
      label="New comment"
      comment="Comment"
      quotedFrom={subject.quotedFrom}
      value={draft}
      onChange={setDraft}
      // The box under the list is about to go, and would take the focus with it.
      {...(view === "new" && { takeWordsRef: toWords })}
      onComment={start}
      onAsk={ask}
      contextSlot={contextSlot}
      compact={subject.references !== undefined}
      {...(drafted && {
        placeholder: region
          ? "Comment on this region"
          : drafted.kind === "time"
            ? "Comment on this time"
            : "Comment on this place",
      })}
    >
      {stale && shown !== "" && (
        <div className="document-discussions-target">
          <p role="alert" className="discussion-muted">
            The place for these words was picked on another version of the File.
            Pick it again, or comment on the whole File.
          </p>
          <Button
            type="button"
            variant="link"
            size="inline"
            onClick={() => setPlace(null)}
          >
            Comment on the whole File instead
          </Button>
        </div>
      )}
      {preview.controls}
      {picture && (
        <div className="document-discussions-target">
          {pickRegion}
          {region && (
            <IconButton
              label="Comment on the whole File instead"
              size="icon-control"
              onClick={() => setDrafted(null)}
            >
              <DesktopIcon name="X" />
            </IconButton>
          )}
        </div>
      )}
      {picture && picking && <PickHint />}
    </AskComposer>
  );

  const fresh = (chrome: PanelChrome) => (
    <NewDiscussion
      chrome={chrome}
      quote={
        (drafted && subject.quoteFor?.(drafted)) || {
          label: drafted ? placeName(drafted) : subject.wholeLabel,
          text: drafted ? placeWords(drafted) || undefined : undefined,
        }
      }
      composer={composer}
      {...(subject.references && { references: extra })}
    />
  );

  const overlay = sourceId && picture && (
    <RegionLayer
      pins={pins}
      active={active}
      onPin={(id) => {
        setView(id);
        setOpen(true);
      }}
      picking={picking}
      draft={region}
      onPick={(picked) => {
        setDrafted(picked);
        setPicking(false);
        // The comment is written in the panel, which may still be closed.
        setOpen(true);
      }}
      onCancel={() => {
        setPicking(false);
        subject.onPickCancel?.();
      }}
    />
  );

  return {
    revision,
    open,
    view,
    setView,
    setOpen,
    setDrafted,
    list,
    items,
    drafted,
    region,
    picking,
    setPicking,
    preview,
    pickRegion,
    toggle,
    toggleOpen,
    hide,
    close,
    fresh,
    composer,
    overlay,
  };
}
