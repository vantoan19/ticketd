/**
 * Discussions on a File: the viewer's button, the panel beside the File and the pins on a
 * picture. Writing a comment starts no Chat.
 */
import { useRef, useState } from "react";
import { MessageSquare, X } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import {
  discussions,
  type Discussion,
  type FileLocator,
} from "@/lib/api/discussions";
import { currentMs, seekTo } from "./media-player";
import { formatTime, type TimeSpan } from "./media-time";
import { RegionLayer, type Pin } from "./RegionLayer";
import type { Region } from "./region";
import { Composer, Thread } from "./Thread";
import { TimePicker } from "./TimePicker";
import { useDiscussionList } from "./use-discussion-list";
import "./discussions.css";

const WHOLE: FileLocator = { kind: "whole" };

export function useFileDiscussions({
  fileId,
  revisionId,
  shownLocator,
  picture,
  media = false,
  onViewRevision,
}: {
  /** Null while there is no File to discuss. */
  fileId: string | null;
  /** The earlier revision on screen, if it is not the current one. */
  revisionId?: string | undefined;
  /** The stored bytes on screen, so a replacement is never pinned unseen. */
  shownLocator: string | null;
  /** Whether a picture is showing, which is what can hold a region. */
  picture: boolean;
  /** Whether audio or video is showing, which is what can hold a time. */
  media?: boolean;
  onViewRevision?: ((revisionId: string) => void) | undefined;
}) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [region, setRegion] = useState<Region | null>(null);
  const [picking, setPicking] = useState(false);
  const [time, setTime] = useState<TimeSpan | null>(null);
  const [player, setPlayer] = useState<HTMLMediaElement | null>(null);
  const [pastEnd, setPastEnd] = useState<string | null>(null);
  const [active, setActive] = useState<string | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  // Words typed about one File are never sent to another.
  const [draftedOn, setDraftedOn] = useState(fileId);
  if (draftedOn !== fileId) {
    setDraftedOn(fileId);
    setDraft("");
  }
  const list = useDiscussionList({
    sourceId: fileId,
    load: discussions.listFile,
    reloadKey: shownLocator ?? "",
  });
  const { items, write } = list;
  // A region belongs to the bytes it was picked on.
  const shown = `${fileId}/${revisionId}/${shownLocator}`;
  const [pickedOn, setPickedOn] = useState(shown);
  if (pickedOn !== shown) {
    setPickedOn(shown);
    setRegion(null);
    setPicking(false);
    setActive(null);
    setTime(null);
    setPastEnd(null);
  }
  const picked: FileLocator | null = media
    ? time && { kind: "time", ...time }
    : region;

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
  const pins: Pin[] = items.flatMap((item, index) => {
    const locator = item.file?.pinned.locator;
    return locator?.kind === "image_region" &&
      !item.resolved_at &&
      onScreen(item)
      ? [{ id: item.id, number: index + 1, region: locator }]
      : [];
  });

  const start = async () => {
    const words = draft.trim();
    if (!fileId || !words) return;
    const to = target(picked ?? WHOLE);
    const saved = await write(
      JSON.stringify(["start", to, words]),
      "add the comment",
      (requestId) => discussions.startFile(fileId, to, words, requestId),
    );
    if (saved) {
      setDraft("");
      setRegion(null);
      setTime(null);
    }
  };
  const move = (item: Discussion, locator: FileLocator) => {
    const to = target(locator);
    void write(
      JSON.stringify(["relocate", item.id, to]),
      "move the comment",
      (requestId) => discussions.relocateFile(item.id, to, requestId),
    );
  };
  const play = async (id: string, span: TimeSpan) => {
    if (!player) return;
    setPastEnd(null);
    if (await seekTo(player, span)) player.focus();
    else setPastEnd(id);
  };
  const close = () => {
    setOpen(false);
    setPicking(false);
    toggle.current?.focus();
  };

  const button = fileId && (
    <Button
      ref={toggle}
      type="button"
      variant="ghost"
      size="compact"
      aria-pressed={open}
      aria-label={list.unresolved ? `Comments (${list.count})` : "Comments"}
      onClick={() => {
        setOpen(!open);
        setPicking(false);
      }}
    >
      <MessageSquare aria-hidden="true" />
      {list.unresolved > 0 && list.count}
    </Button>
  );

  const panel = fileId && open && (
    <aside
      className="document-discussions file-discussions"
      aria-label="Comments"
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
    >
      <header className="document-discussions-head">
        <h2>Comments</h2>
        <Button
          type="button"
          variant="ghost"
          size="compact"
          aria-pressed={list.resolved}
          onClick={() => list.setResolved((value) => !value)}
        >
          Show resolved
        </Button>
        <IconButton label="Close comments" size="icon-compact" onClick={close}>
          <X />
        </IconButton>
      </header>
      {list.failure && (
        <FailureAlert
          size="compact"
          failure={list.failure}
          onRetry={list.reload}
        />
      )}
      <Composer
        label="New comment"
        submit="Comment"
        value={draft}
        onChange={setDraft}
        onSubmit={start}
        placeholder={
          picked
            ? media
              ? "Comment on this time"
              : "Comment on this region"
            : "Comment on the whole File"
        }
      >
        {media && (
          <TimePicker
            value={time}
            onChange={setTime}
            currentMs={() => (player ? currentMs(player) : null)}
          />
        )}
        {picture && (
          <div className="document-discussions-target">
            <Button
              type="button"
              variant="outline"
              size="compact"
              aria-pressed={picking}
              onClick={() => setPicking(!picking)}
            >
              {region ? "Pick another region" : "Pick a region"}
            </Button>
            {region && (
              <IconButton
                label="Comment on the whole File instead"
                size="icon-compact"
                onClick={() => setRegion(null)}
              >
                <X />
              </IconButton>
            )}
          </div>
        )}
      </Composer>
      <ul className="document-discussions-list">
        {items.map((item, index) => {
          const anchor = item.file;
          if (!anchor) return null;
          const state = item.anchor_state.state;
          const lost = state === "changed" || state === "unavailable";
          const pinned = anchor.pinned;
          return (
            <Thread
              key={item.id}
              discussion={item}
              readOnly={false}
              selection={null}
              reloadKey={list.reloadKey}
              write={write}
              location={
                <div
                  className="document-discussions-target"
                  aria-current={item.id === active || undefined}
                >
                  {pinned.locator.kind === "time" && onScreen(item) ? (
                    <Button
                      type="button"
                      variant="link"
                      size="inline"
                      aria-label={`Play ${formatTime(pinned.locator)}`}
                      onClick={() => {
                        if (pinned.locator.kind === "time")
                          void play(item.id, pinned.locator);
                      }}
                    >
                      {formatTime(pinned.locator)}
                    </Button>
                  ) : (
                    <span className="document-discussion-author">
                      {pinned.locator.kind === "time"
                        ? formatTime(pinned.locator)
                        : pinned.locator.kind === "image_region"
                          ? `Region ${index + 1}`
                          : "Whole File"}
                    </span>
                  )}
                  {item.id === pastEnd && (
                    <span role="status">Past the end of this File</span>
                  )}
                  {state === "changed" && (
                    <Badge variant="filled">File changed</Badge>
                  )}
                  {state === "unavailable" && (
                    <Badge variant="filled">File unavailable</Badge>
                  )}
                  {anchor.original.filename !== pinned.filename && (
                    <span className="document-discussion-author">
                      First pinned on {anchor.original.filename}
                    </span>
                  )}
                  {pinned.locator.kind === "image_region" && onScreen(item) && (
                    <Button
                      type="button"
                      variant="link"
                      size="inline"
                      onClick={() => setActive(item.id)}
                    >
                      Show region
                    </Button>
                  )}
                  {state === "changed" &&
                    anchor.reviewed_available &&
                    pinned.revision_id &&
                    pinned.revision_id !== revisionId &&
                    onViewRevision && (
                      <Button
                        type="button"
                        variant="link"
                        size="inline"
                        onClick={() => {
                          if (pinned.revision_id)
                            onViewRevision(pinned.revision_id);
                        }}
                      >
                        View reviewed version
                      </Button>
                    )}
                </div>
              }
              moves={
                lost &&
                !revisionId && (
                  <>
                    <Button
                      type="button"
                      variant="outline"
                      size="compact"
                      disabled={!picked}
                      title={
                        picked
                          ? undefined
                          : media
                            ? "Pick a time first"
                            : "Pick a region first"
                      }
                      onClick={() => picked && move(item, picked)}
                    >
                      {media ? "Move to picked time" : "Move to picked region"}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="compact"
                      onClick={() => move(item, WHOLE)}
                    >
                      Move to whole File
                    </Button>
                  </>
                )
              }
            />
          );
        })}
      </ul>
      {list.next !== null && (
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={list.loadMore}
        >
          Show more
        </Button>
      )}
    </aside>
  );

  const overlay = fileId && picture && (
    <RegionLayer
      pins={pins}
      active={active}
      onPin={(id) => {
        setActive(id);
        setOpen(true);
      }}
      picking={picking}
      draft={region}
      onPick={(picked) => {
        setRegion(picked);
        setPicking(false);
      }}
      onCancel={() => setPicking(false)}
    />
  );

  return {
    button,
    panel,
    overlay,
    /** Given to the audio or video player, so a pinned time can be returned to. */
    mediaRef: setPlayer,
    open,
    hide: () => {
      setOpen(false);
      setPicking(false);
    },
  };
}
