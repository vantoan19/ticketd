/**
 * Discussions on a File: the viewer's button, the panel beside the File and the pins on a
 * picture. Writing a comment starts no Chat.
 */
import { useContext, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  discussions,
  type Discussion,
  type FileLocator,
} from "@/lib/api/discussions";
import { agentRequests } from "@/lib/api/agent-requests";
import { useChatFeature } from "@/features/chats/use-chats";
import { TicketNavigation } from "@/features/tickets/navigation";
import { AskComposer } from "./AskComposer";
import { DiscussionPanel, type PanelView } from "./DiscussionPanel";
import { unlessSent, useKept } from "./kept";
import { NewDiscussion } from "./NewDiscussion";
import type { PanelChrome, Quote } from "./PanelShell";
import { placeName, placeWords } from "./place-words";
import { RegionLayer, type Pin } from "./RegionLayer";
import { returned, useReturnedDiscussion } from "./return-to";
import { Thread } from "./Thread";
import { useDiscussionList } from "./use-discussion-list";
import { usePreviewPlaces, type PreviewPlaceKind } from "./use-preview-places";
import "./discussions.css";
import "./hosts.css";

const WHOLE: FileLocator = { kind: "whole" };

export function useFileDiscussions({
  fileId,
  revisionId,
  shownLocator,
  picture,
  onViewRevision,
  places = null,
  onLeave,
}: {
  /** Null while there is no File to discuss. */
  fileId: string | null;
  /** The earlier revision on screen, if it is not the current one. */
  revisionId?: string | undefined;
  /** The stored bytes on screen, so a replacement is never pinned unseen. */
  shownLocator: string | null;
  /** Whether a picture is showing, which is what can hold a region. */
  picture: boolean;
  onViewRevision?: ((revisionId: string) => void) | undefined;
  /** Set when the preview on screen can hold regions, passages or times. */
  places?: PreviewPlaceKind | null | undefined;
  /** Closes a viewer that would cover the ticket being opened. */
  onLeave?: (() => void) | undefined;
}) {
  // Also moves when an Agent's Chat does, so pickup is shown as it happens.
  const { revision } = useChatFeature();
  const openTicket = useContext(TicketNavigation);
  const [open, setOpen] = useState(false);
  // Words typed about one File are never sent to another.
  const [draft, setDraft] = useKept(`file:${fileId}`, "");
  const back = useReturnedDiscussion(fileId);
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
    sourceId: fileId,
    load: discussions.listFile,
    reloadKey: shownLocator ?? "",
    returning: back,
  });
  const { items, write } = list;
  // The discussion on screen, when one is: the panel picks the only one by itself.
  const current =
    items.find((item) => item.id === view) ??
    (view === null && items.length === 1 ? items[0] : undefined);
  const active = current?.id ?? null;
  const moved = (item: Discussion) =>
    item.anchor_state.state === "changed" ||
    item.anchor_state.state === "unavailable";
  // A place belongs to the bytes it was picked on. It is kept with the words, and
  // never moved to other bytes without the person saying so.
  const shown = `${fileId}/${revisionId}/${shownLocator}`;
  const [place, setPlace] = useKept<{
    on: string;
    locator: FileLocator;
  } | null>(`place:file:${fileId}`, null);
  const stale = place !== null && place.on !== shown;
  const drafted = place && !stale ? place.locator : null;
  const setDrafted = (locator: FileLocator | null) => {
    setPlace(locator && { on: shown, locator });
    // A new place is for a new comment, unless a discussion is waiting to move there.
    if (locator && !(current && moved(current))) setView("new");
  };
  const region = drafted?.kind === "image_region" ? drafted : null;
  const [pickedOn, setPickedOn] = useState(shown);
  if (pickedOn !== shown) {
    setPickedOn(shown);
    setPicking(false);
    setView(null);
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

  const target = (locator: FileLocator) => ({
    revisionId: revisionId ?? null,
    locator,
    expectedLocator: shownLocator,
  });
  const onScreen = (item: Discussion) =>
    !!item.file?.reviewed_available &&
    (revisionId
      ? item.file.pinned.revision_id === revisionId
      : item.anchor_state.state === "attached");
  const preview = usePreviewPlaces({
    draft: drafted?.kind === "image_region" ? null : drafted,
    setDraft: setDrafted,
    kind: places,
    shown,
    items,
    onScreen,
    active,
    onActive: setView,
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
  if (goal) {
    setReturning(null);
    preview.show(goal);
  }
  const pins: Pin[] = items.flatMap((item, index) => {
    const locator = item.file?.pinned.locator;
    return locator?.kind === "image_region" &&
      !item.resolved_at &&
      onScreen(item)
      ? [{ id: item.id, number: index + 1, region: locator }]
      : [];
  });

  const endPicking = () => {
    setPicking(false);
    preview.stopPicking();
  };
  const written = (words: string, made: string | null) => {
    // Words typed since keep their place.
    if (!setDraft(unlessSent(words))) setPlace(null);
    // The picker would stay over a comment that is already sent.
    endPicking();
    setView(made);
  };
  const start = async () => {
    const words = draft.trim();
    if (!fileId || !words || stale) return false;
    const to = target(drafted ?? WHOLE);
    let made: string | null = null;
    const saved = await write(
      JSON.stringify(["start", to, words]),
      "add the comment",
      async (requestId) => {
        made = (await discussions.startFile(fileId, to, words, requestId))?.id;
      },
    );
    if (saved) written(words, made);
    return saved;
  };
  const askAbout = (to: ReturnType<typeof target>) => ({
    discussionId: null,
    documentId: null,
    selection: null,
    ...(fileId && { file: { attachmentId: fileId, ...to } }),
  });
  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!fileId || !words || stale) return false;
    const to = target(drafted ?? WHOLE);
    let made: string | null = null;
    const sent = await write(
      JSON.stringify(["ask", to, agentId, excluded, words]),
      "send to the Agent",
      async (requestId) => {
        const request = await agentRequests.send(askAbout(to), {
          requestId,
          agentId,
          question: words,
          excluded,
        });
        made = request?.discussion_id ?? null;
      },
    );
    if (sent) written(words, made);
    return sent;
  };
  const move = (item: Discussion, locator: FileLocator) => {
    const to = target(locator);
    void write(
      JSON.stringify(["relocate", item.id, to]),
      "move the comment",
      (requestId) => discussions.relocateFile(item.id, to, requestId),
    );
  };
  const close = () => {
    setOpen(false);
    endPicking();
    toggle.current?.focus();
  };

  const button = fileId && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost"
      size="control"
      aria-pressed={open}
      aria-label={list.unresolved ? `Discussion (${list.count})` : "Discussion"}
      onClick={() => {
        setOpen(!open);
        setView(null);
        endPicking();
      }}
    >
      <DesktopIcon name="MessagesSquare" />
      {list.unresolved > 0 && list.count}
    </Button>
  );

  const regionName = (item: Discussion) => {
    const locator = item.file?.pinned.locator;
    if (!locator) return "Discussion";
    return locator.kind === "image_region"
      ? `Region ${items.indexOf(item) + 1}`
      : placeName(locator);
  };
  const quoteOf = (item: Discussion): Quote => {
    const pinned = item.file?.pinned;
    const words =
      (pinned && placeWords(pinned.locator)) || item.anchor?.original_quote;
    if (!pinned) return { label: "Discussion", text: words, lost: moved(item) };
    // Words are filed under their place; a place with none is quoted by name.
    return {
      label: moved(item)
        ? "Original passage"
        : words
          ? regionName(item)
          : pinned.filename,
      text: words || `${regionName(item)} · ${pinned.filename}`,
      lost: moved(item),
    };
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

  const issueOf = (item: Discussion) => {
    const anchor = item.file;
    if (!anchor || !moved(item)) return null;
    const pinned = anchor.pinned;
    const to = picture ? region : drafted;
    return {
      title:
        item.anchor_state.state === "changed"
          ? "File replaced"
          : "File unavailable",
      text: "The original location is saved. Check the revision before moving the discussion.",
      actions: (
        <>
          {anchor.reviewed_available &&
            pinned.revision_id &&
            pinned.revision_id !== revisionId &&
            onViewRevision && (
              <Button
                type="button"
                variant="edge"
                size="control"
                onClick={() => {
                  if (pinned.revision_id) onViewRevision(pinned.revision_id);
                }}
              >
                View reviewed version
              </Button>
            )}
          {!revisionId && (
            <>
              {pickRegion}
              {preview.controls}
              <Button
                type="button"
                variant="edge"
                size="control"
                disabled={!to}
                onClick={() => {
                  if (to) move(item, to);
                }}
              >
                {picture
                  ? "Move to picked region"
                  : places === "media"
                    ? "Move to picked time"
                    : "Move to picked place"}
              </Button>
              <Button
                type="button"
                variant="edge"
                size="control"
                onClick={() => move(item, WHOLE)}
              >
                Move to whole File
              </Button>
            </>
          )}
        </>
      ),
    };
  };
  const locationOf = (item: Discussion) => {
    const anchor = item.file;
    if (!anchor) return null;
    const pinned = anchor.pinned;
    return (
      <div className="document-discussions-target discussion-location">
        {anchor.original.filename !== pinned.filename && (
          <span className="discussion-muted">
            First pinned on {anchor.original.filename}
          </span>
        )}
        {pinned.locator.kind === "image_region" && onScreen(item) && (
          <Button
            type="button"
            variant="link"
            size="inline"
            onClick={() => setView(item.id)}
          >
            Show region
          </Button>
        )}
        {/* "Original passage" heads the quote, so the place is named here. */}
        {moved(item) && placeWords(pinned.locator) && (
          <span className="discussion-muted">{placeName(pinned.locator)}</span>
        )}
        {preview.reference(item)}
        {/* A discussion that moved has the controls, which say it already. */}
        {!moved(item) && preview.status}
      </div>
    );
  };

  const fresh = (chrome: PanelChrome) => (
    <NewDiscussion
      chrome={chrome}
      quote={{
        label: drafted ? placeName(drafted) : "Whole File",
        text: drafted ? placeWords(drafted) || undefined : undefined,
      }}
      composer={(contextSlot) => (
        <AskComposer
          keptKey={`file:${fileId}`}
          target={askAbout(target(drafted ?? WHOLE))}
          blocked={stale}
          label="New comment"
          comment="Comment"
          quotedFrom="About this File"
          value={draft}
          onChange={setDraft}
          onComment={start}
          onAsk={ask}
          contextSlot={contextSlot}
          {...(drafted && {
            placeholder: region
              ? "Comment on this region"
              : drafted.kind === "time"
                ? "Comment on this time"
                : "Comment on this place",
          })}
        >
          {stale && shownLocator !== null && (
            <div className="document-discussions-target">
              <p role="alert" className="discussion-muted">
                The place for these words was picked on another version of the
                File. Pick it again, or comment on the whole File.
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
                  onClick={() => setPlace(null)}
                >
                  <DesktopIcon name="X" />
                </IconButton>
              )}
            </div>
          )}
        </AskComposer>
      )}
    />
  );

  const panel = fileId && open && (
    <DiscussionPanel
      className="file-discussions"
      groups={[{ label: "On the File", items }]}
      words={(item) =>
        (item.file && placeWords(item.file.pinned.locator)) ||
        (item.file?.pinned.locator.kind === "whole"
          ? (item.first_entry?.body ?? "Whole File")
          : regionName(item))
      }
      view={view}
      onView={setView}
      failure={list.failure}
      onRetry={list.reload}
      resolved={list.resolved}
      onResolved={list.setResolved}
      more={list.next === null ? undefined : list.loadMore}
      onClose={close}
      fresh={fresh}
      thread={(item, chrome) => (
        <Thread
          discussion={item}
          chrome={chrome}
          readOnly={false}
          selection={null}
          canSelect={false}
          whole="File"
          quote={quoteOf(item)}
          location={locationOf(item)}
          issue={issueOf(item)}
          reloadKey={`${list.reloadKey}:${revision}`}
          write={write}
          onLeave={onLeave}
          onResolved={() => {
            list.setResolved(true);
            setView(item.id);
          }}
          onSaved={list.reload}
          onOpenTicket={
            openTicket
              ? (reference) => {
                  onLeave?.();
                  openTicket(reference);
                }
              : undefined
          }
        />
      )}
    />
  );

  const overlay = fileId && picture && (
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
      }}
      onCancel={() => setPicking(false)}
    />
  );

  return {
    button,
    panel,
    overlay,
    pdf: preview.pdf,
    html: preview.html,
    media: preview.media,
    open,
    hide: () => {
      setOpen(false);
      endPicking();
    },
  };
}
