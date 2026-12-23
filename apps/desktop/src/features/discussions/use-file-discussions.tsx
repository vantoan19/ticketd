/**
 * Discussions on a File: the viewer's button, the panel beside the File and the pins on a
 * picture. Writing a comment starts no Chat.
 */
import { useContext, useEffect, useRef, useState } from "react";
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
import { agentRequests } from "@/lib/api/agent-requests";
import { useChatFeature } from "@/features/chats/use-chats";
import { TicketNavigation } from "@/features/tickets/navigation";
import { AskComposer } from "./AskComposer";
import { useKept } from "./kept";
import { RegionLayer, type Pin } from "./RegionLayer";
import type { Region } from "./region";
import { returned, useReturnedDiscussion } from "./return-to";
import { Thread } from "./Thread";
import { useDiscussionList } from "./use-discussion-list";
import "./discussions.css";

const WHOLE: FileLocator = { kind: "whole" };

export function useFileDiscussions({
  fileId,
  revisionId,
  shownLocator,
  picture,
  onViewRevision,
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
  const [region, setRegion] = useState<Region | null>(null);
  const [picking, setPicking] = useState(false);
  const [active, setActive] = useState<string | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const list = useDiscussionList({
    sourceId: fileId,
    load: discussions.listFile,
    reloadKey: shownLocator ?? "",
    onScreen: open,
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
  }

  // Coming back from the Chat: the panel opens at the pin it is about.
  if (back && !open) setOpen(true);
  if (back && active !== back) {
    setActive(back);
    // The one asked for may be resolved.
    list.setResolved(true);
  }
  const found = items.some((item) => item.id === back);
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
    const to = target(region ?? WHOLE);
    const saved = await write(
      JSON.stringify(["start", to, words]),
      "add the comment",
      (requestId) => discussions.startFile(fileId, to, words, requestId),
    );
    if (saved) {
      setDraft("");
      setRegion(null);
    }
  };
  const askAbout = (to: ReturnType<typeof target>) => ({
    discussionId: null,
    documentId: null,
    selection: null,
    ...(fileId && { file: { attachmentId: fileId, ...to } }),
  });
  const ask = async (agentId: string, excluded: string[]) => {
    const words = draft.trim();
    if (!fileId || !words) return false;
    const to = target(region ?? WHOLE);
    const sent = await write(
      JSON.stringify(["ask", to, agentId, excluded, words]),
      "send to the Agent",
      (requestId) =>
        agentRequests.send(askAbout(to), {
          requestId,
          agentId,
          question: words,
          excluded,
        }),
    );
    if (sent) {
      setDraft("");
      setRegion(null);
    }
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
      <AskComposer
        keptKey={`file:${fileId}`}
        target={askAbout(target(region ?? WHOLE))}
        label="New comment"
        comment="Comment"
        quotedFrom="About this File"
        value={draft}
        onChange={setDraft}
        onComment={start}
        onAsk={ask}
        placeholder={
          region ? "Comment on this region" : "Comment on the whole File"
        }
      >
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
      </AskComposer>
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
              reloadKey={`${list.reloadKey}:${revision}`}
              write={write}
              focused={item.id === active}
              onSaved={list.reload}
              onOpenTicket={
                openTicket
                  ? (reference) => {
                      onLeave?.();
                      openTicket(reference);
                    }
                  : undefined
              }
              location={
                <div
                  className="document-discussions-target"
                  aria-current={item.id === active || undefined}
                >
                  <span className="document-discussion-author">
                    {pinned.locator.kind === "image_region"
                      ? `Region ${index + 1}`
                      : "Whole File"}
                  </span>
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
                      disabled={!region}
                      title={region ? undefined : "Pick a region first"}
                      onClick={() => region && move(item, region)}
                    >
                      Move to picked region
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
    open,
    hide: () => {
      setOpen(false);
      setPicking(false);
    },
  };
}
