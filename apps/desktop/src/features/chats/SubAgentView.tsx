import {
  useCallback,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import { GitBranch, Info, Square, Unplug, X } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { Reference } from "@/components/ui/reference";
import {
  useChatClient,
  type SubAgentLinkedTicket,
} from "@/features/chats/client";
import { duration, goneWords } from "@/features/chats/model";
import { SubAgentTray } from "@/features/chats/SubAgentTray";
import { InSubAgent } from "@/features/chats/sub-agent-context";
import { syncSubAgentLinkWorkspaceGeneration } from "@/features/chats/sub-agent-link-writes";
import { useSubAgentTicketLinks } from "@/features/chats/use-sub-agent-ticket-links";
import { endingWords } from "@/features/chats/sub-agent-words";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
import { useChatFeature } from "@/features/chats/use-chats";
import { useNow } from "@/features/chats/use-now";
import {
  JumpToLatest,
  Transcript,
  type TranscriptActions,
} from "@/features/chats/Transcript";
import {
  ReadingContext,
  useTranscriptScroll,
} from "@/features/chats/use-transcript-scroll";
import { BesideTicket, TicketNavigation } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { noun, plural } from "@/lib/format";

/** The brief the main agent gave the sub-agent, where a message would be. */
function Brief({ view }: { view: SubAgentViewData }) {
  const { brief } = view;
  const text = useRef<HTMLQuoteElement>(null);
  const [open, setOpen] = useState(false);
  // Four lines, then Show more; only a brief that is cut has the control.
  const [cut, setCut] = useState(false);
  // Measured again when the pane changes width: a brief that fit can be cut.
  useLayoutEffect(() => {
    const box = text.current;
    if (!box || open) return;
    const measure = () => setCut(box.scrollHeight > box.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    return () => observer.disconnect();
  }, [brief.text, open]);
  return (
    <div className="chat-part" data-kind="brief" data-anchor="">
      <figure className="chat-brief">
        <figcaption className="chat-brief-source">{brief.source}</figcaption>
        {brief.text && (
          <blockquote
            ref={text}
            className="chat-brief-text"
            data-open={open ? "" : undefined}
            data-unreported={brief.reported ? undefined : ""}
          >
            {brief.text}
          </blockquote>
        )}
        {(cut || open) && (
          <button
            type="button"
            className="chat-brief-more"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? "Show less" : "Show more"}
          </button>
        )}
      </figure>
    </div>
  );
}

function SubAgentTelemetry({ view }: { view: SubAgentViewData }) {
  const { agent, ancestors } = view;
  const running = agent.status === "running";
  const now = useNow(running);
  const elapsed =
    (running ? now : Date.parse(agent.ended_at ?? "")) -
    Date.parse(agent.started_at);
  const depth = ancestors.length + 1;
  const tokens = agent.usage?.total_tokens;
  return (
    <div className="chat-subagent-meta">
      <ul aria-label="Sub-agent details" className="chat-subagent-telemetry">
        <li className="flex items-center gap-1 text-foreground">
          <GitBranch size={12} aria-hidden />
          <span className="sr-only">Depth {depth}</span>
          <span aria-hidden>L{depth}</span>
        </li>
        {agent.capabilities.model && agent.model && (
          <li className="font-medium text-foreground">{agent.model}</li>
        )}
        {Number.isFinite(elapsed) && (
          <li>
            <span className="sr-only">Duration </span>
            {duration(elapsed)}
          </li>
        )}
        <li>{plural(agent.steps_count, "step")}</li>
        {agent.files_changed > 0 && (
          <li>{plural(agent.files_changed, "file")} changed</li>
        )}
        {tokens !== undefined && (
          <li>
            {tokens.toLocaleString()} {noun(tokens, "token")}
          </li>
        )}
      </ul>
    </div>
  );
}

/**
 * Clickable Ticket chips linked to the sub-agent, matching `.chat-linked` calm.
 * Unlinking records per-sub-agent suppression and offers a compact inline Undo.
 */
function SubAgentLinkedTickets({
  chatId,
  agentId,
  tickets,
  scrolled,
  onFocusFallback,
}: {
  chatId: string;
  agentId: string;
  tickets: readonly SubAgentLinkedTicket[];
  scrolled: boolean;
  onFocusFallback?: () => void;
}) {
  const openTicket = useContext(TicketNavigation);
  const beside = useContext(BesideTicket);
  const {
    visibleTickets,
    undone,
    error,
    undoButton,
    undoBanner,
    chipNodes,
    chipButtons,
    unlink,
    undo,
  } = useSubAgentTicketLinks({ chatId, agentId, tickets, onFocusFallback });

  if (visibleTickets.length === 0 && !undone && !error) return null;

  return (
    <div
      className="chat-linked chat-subagent-linked"
      data-scrolled={scrolled ? "" : undefined}
    >
      <div className="chat-subagent-linked-wrap">
        {visibleTickets.length > 0 && (
          <div
            className="chat-subagent-linked-list"
            role="group"
            aria-label="Linked tickets"
          >
            {visibleTickets.map((ticket) => {
              const gone = ticket.trashed ? goneWords("trashed") : "";
              const name = `${ticket.reference} ${ticket.title}${gone}`;
              return (
                <span
                  key={ticket.id}
                  ref={(node) => {
                    if (node) chipNodes.current.set(ticket.id, node);
                    else chipNodes.current.delete(ticket.id);
                  }}
                  className="chat-chip"
                  data-trashed={ticket.trashed ? "" : undefined}
                >
                  <button
                    ref={(node) => {
                      if (node) chipButtons.current.set(ticket.id, node);
                      else chipButtons.current.delete(ticket.id);
                    }}
                    type="button"
                    aria-label={`Open ${ticket.reference} ${ticket.title}, ${ticket.status}${gone}`}
                    aria-current={
                      ticket.reference === beside ? "true" : undefined
                    }
                    onKeyDown={(event) => {
                      if (event.key === "Delete") {
                        event.preventDefault();
                        void unlink(ticket);
                      }
                    }}
                    onClick={() => openTicket?.(ticket.reference)}
                  >
                    <StatusIcon status={ticket.status} size={14} decorative />
                    <Reference>{ticket.reference}</Reference>
                    <span className="chat-chip-title">{ticket.title}</span>
                    {ticket.trashed && (
                      <span className="chat-chip-trashed">{gone}</span>
                    )}
                  </button>
                  <button
                    type="button"
                    aria-label={`Remove the link to ${name}`}
                    onClick={() => void unlink(ticket)}
                  >
                    <X size={14} aria-hidden />
                  </button>
                </span>
              );
            })}
          </div>
        )}
        {undone && (
          <div ref={undoBanner} className="chat-subagent-undo" role="status">
            <span>
              {undone.confirmed ? (
                <>
                  Removed the link to{" "}
                  <Reference>{undone.ticket.reference}</Reference> · Auto-relink
                  suppressed
                </>
              ) : (
                <>
                  Removing the link to{" "}
                  <Reference>{undone.ticket.reference}</Reference>…
                </>
              )}
            </span>
            <Button
              ref={undoButton}
              variant="ghost"
              size="xs"
              aria-label={`Undo removing link to ${undone.ticket.reference}`}
              onClick={() => void undo(undone.ticket)}
            >
              Undo
            </Button>
          </div>
        )}
        {error && (
          <p className="chat-fine" role="alert">
            {error}
          </p>
        )}
      </div>
    </div>
  );
}

/**
 * A sub-agent's transcript, in the Chat's pane: its brief, its work and how it
 * ended. Its tray stays in view as the transcript scrolls.
 */
export function SubAgentView({
  view,
  actions,
  historyControl,
  historyStart,
  tray,
}: {
  view: SubAgentViewData;
  actions: TranscriptActions;
  historyControl?: ReactNode;
  historyStart: number | null;
  tray: Omit<ComponentProps<typeof SubAgentTray>, "view" | "focusConversation">;
}) {
  const { chat, agent } = view;
  const client = useChatClient();
  const { workspaceGeneration = 0 } = useChatFeature();
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const [scrolled, setScrolled] = useState(false);
  const { root, content, marker, following, reading, follow, onScroll } =
    useTranscriptScroll(`${chat.id}/${agent.id}`, { historyStart });
  useLayoutEffect(() => {
    syncSubAgentLinkWorkspaceGeneration(client, workspaceGeneration);
  }, [client, workspaceGeneration]);
  const focusConversation = useCallback(
    () => root.current?.focus({ preventScroll: true }),
    [root],
  );
  const ending = view.ending && endingWords(view.ending, chat.harness.name);
  return (
    <OverlayBoundary element={body}>
      <div ref={setBody} className="chat-body">
        <SubAgentTelemetry view={view} />
        <SubAgentLinkedTickets
          key={`${workspaceGeneration}:${chat.id}:${agent.id}`}
          chatId={chat.id}
          agentId={agent.native_id ?? agent.id}
          tickets={agent.linked_tickets ?? []}
          scrolled={scrolled}
          onFocusFallback={focusConversation}
        />
        <div className="chat-reading">
          <ReadingContext value={reading}>
            <div
              ref={root}
              className="chat-scroll q-scroll"
              tabIndex={0}
              aria-label="Conversation"
              onScroll={(event) => {
                onScroll();
                setScrolled(event.currentTarget.scrollTop > 0);
              }}
            >
              <InSubAgent value>
                <Transcript
                  chat={chat}
                  items={view.items}
                  parts={view.parts}
                  actions={actions}
                  readOnly
                  markerRef={marker}
                  contentRef={content}
                  lead={
                    <>
                      <Brief view={view} />
                      {historyControl}
                      {view.limits && (
                        <div className="chat-part" data-kind="note">
                          <p className="chat-line chat-note chat-subagent-note">
                            <Info size={16} aria-hidden />
                            <span>
                              {`${chat.harness.name} doesn't report a sub-agent's messages or when it finishes, and can't stop one alone. ticketd shows its steps and counts it as ended when the turn ends.`}
                            </span>
                          </p>
                        </div>
                      )}
                    </>
                  }
                  trail={
                    ending && (
                      <div className="chat-end" data-anchor="">
                        <p className="chat-line chat-end-marker">
                          <span className="chat-row-icon" aria-hidden="true">
                            {ending.icon === "unplug" ? (
                              <Unplug size={16} />
                            ) : (
                              <Square
                                size={12}
                                fill="currentColor"
                                className="chat-stop-mark"
                              />
                            )}
                          </span>
                          <span>{ending.text}</span>
                        </p>
                      </div>
                    )
                  }
                />
              </InSubAgent>
            </div>
          </ReadingContext>
          <JumpToLatest
            shown={!following}
            items={view.items}
            onJump={() => follow()}
          />
        </div>
        <footer
          className="chat-dock"
          role="region"
          aria-label="Sub-agent status and actions"
        >
          <SubAgentTray
            {...tray}
            view={view}
            focusConversation={focusConversation}
          />
        </footer>
      </div>
    </OverlayBoundary>
  );
}
