import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Info, Square, Unplug, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { Reference } from "@/components/ui/reference";
import {
  useChatClient,
  type SubAgentLinkedTicket,
  type TranscriptItem,
} from "@/features/chats/client";
import {
  duration,
  goneWords,
  requestLabel,
  turnStatus,
  type PendingRequest,
} from "@/features/chats/model";
import { useNow } from "@/features/chats/use-now";
import { InSubAgent } from "@/features/chats/sub-agent-context";
import { endingWords } from "@/features/chats/sub-agent-words";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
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

/** "Working · 2m 10s" with Stop, for a sub-agent the harness can stop alone. */
export function SubAgentControl({
  view,
  onStop,
}: {
  view: SubAgentViewData;
  onStop: () => void;
}) {
  const { agent } = view;
  const now = useNow(agent.status === "running");
  const started = Date.parse(agent.started_at);
  const elapsed = now - started;
  return (
    <div className="chat-subagent-foot" role="status" aria-live="polite">
      <span className="chat-subagent-foot-words">
        {view.items.some((item) => item.kind !== "turn")
          ? "Working"
          : "Starting"}
        {/* The live region says the state; the clock ticks without being read. */}
        {elapsed >= 1000 && (
          <span aria-hidden="true"> · {duration(elapsed)}</span>
        )}
      </span>
      <span className="chat-spacer" />
      <Button
        variant="ghost"
        size="compact"
        aria-label={`Stop ${agent.title}`}
        onClick={onStop}
      >
        <Square className="chat-stop-mark" fill="currentColor" aria-hidden />
        Stop
      </Button>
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
}: {
  chatId: string;
  agentId: string;
  tickets: readonly SubAgentLinkedTicket[];
  scrolled: boolean;
}) {
  const client = useChatClient();
  const openTicket = useContext(TicketNavigation);
  const beside = useContext(BesideTicket);
  const [hiddenIds, setHiddenIds] = useState<string[]>([]);
  const [restoredTickets, setRestoredTickets] = useState<
    SubAgentLinkedTicket[]
  >([]);
  const [undone, setUndone] = useState<SubAgentLinkedTicket | null>(null);
  const [error, setError] = useState<string | null>(null);
  const undoButton = useRef<HTMLButtonElement>(null);
  const chipButtons = useRef(new Map<string, HTMLButtonElement>());
  const chipFocusId = useRef<string | null>(null);
  const focusUndo = useRef(false);
  const writeChains = useRef(new Map<string, Promise<void>>());
  const writeSeq = useRef(new Map<string, number>());
  const undoOwnerSeq = useRef(0);
  const confirmedPresent = useRef(new Map<string, boolean>());
  const latestTickets = useRef(tickets);
  const [prevTicketIds, setPrevTicketIds] = useState<string[]>(() =>
    tickets.map((ticket) => ticket.id),
  );

  const keyFor = (ticketId: string) => `${chatId}:${agentId}:${ticketId}`;
  const currentIds = tickets.map((ticket) => ticket.id);
  const idsChanged =
    currentIds.length !== prevTicketIds.length ||
    currentIds.some((id, index) => id !== prevTicketIds[index]);
  if (idsChanged) {
    const addedIds = currentIds.filter((id) => !prevTicketIds.includes(id));
    setPrevTicketIds(currentIds);
    setHiddenIds((current) =>
      current.filter((id) => currentIds.includes(id) && !addedIds.includes(id)),
    );
    setRestoredTickets((current) =>
      current.filter((item) => !currentIds.includes(item.id)),
    );
    if (undone && addedIds.includes(undone.id)) {
      setUndone(null);
    }
  }

  useEffect(() => {
    latestTickets.current = tickets;
    const presentSet = new Set(tickets.map((ticket) => ticket.id));
    const prefix = `${chatId}:${agentId}:`;
    for (const id of presentSet) {
      const key = `${prefix}${id}`;
      if (!writeChains.current.has(key)) {
        confirmedPresent.current.set(key, true);
      }
    }
    for (const key of confirmedPresent.current.keys()) {
      if (!key.startsWith(prefix)) continue;
      const ticketId = key.slice(prefix.length);
      if (!presentSet.has(ticketId) && !writeChains.current.has(key)) {
        confirmedPresent.current.set(key, false);
      }
    }
  }, [chatId, agentId, tickets]);

  const visibleTickets = (() => {
    const base = tickets.filter((ticket) => !hiddenIds.includes(ticket.id));
    const extras = restoredTickets.filter(
      (ticket) =>
        !hiddenIds.includes(ticket.id) &&
        !base.some((existing) => existing.id === ticket.id),
    );
    return extras.length > 0 ? [...base, ...extras] : base;
  })();

  useLayoutEffect(() => {
    if (focusUndo.current && undone) {
      focusUndo.current = false;
      undoButton.current?.focus();
    }
  }, [undone]);

  useLayoutEffect(() => {
    const id = chipFocusId.current;
    if (!id) return;
    const button = chipButtons.current.get(id);
    if (button) {
      chipFocusId.current = null;
      button.focus();
    }
  }, [visibleTickets]);

  if (visibleTickets.length === 0 && !undone && !error) return null;

  const enqueueLinkWrite = (
    ticketId: string,
    present: boolean,
    onError: (reason: unknown, confirmed: boolean) => void,
  ) => {
    const key = keyFor(ticketId);
    if (!confirmedPresent.current.has(key)) {
      confirmedPresent.current.set(
        key,
        latestTickets.current.some((item) => item.id === ticketId),
      );
    }
    const seq = (writeSeq.current.get(key) ?? 0) + 1;
    writeSeq.current.set(key, seq);
    const run = async () => {
      try {
        await client.setSubAgentTicketLink(chatId, agentId, ticketId, present);
        confirmedPresent.current.set(key, present);
      } catch (reason) {
        if (writeSeq.current.get(key) === seq) {
          const confirmed =
            confirmedPresent.current.get(key) ??
            latestTickets.current.some((item) => item.id === ticketId);
          onError(reason, confirmed);
        }
      }
    };
    const previous = writeChains.current.get(key);
    const next = (
      previous ? previous.catch(() => undefined).then(run) : run()
    ).finally(() => {
      if (writeChains.current.get(key) === next) {
        writeChains.current.delete(key);
      }
    });
    writeChains.current.set(key, next);
    return next;
  };

  const reconcileRollback = (
    ticket: SubAgentLinkedTicket,
    confirmed: boolean,
    stripSeq: number,
    reason: unknown,
    fallbackMessage: string,
  ) => {
    const ownsUndo = undoOwnerSeq.current === stripSeq;
    if (confirmed) {
      setHiddenIds((current) => current.filter((id) => id !== ticket.id));
      if (!latestTickets.current.some((item) => item.id === ticket.id)) {
        setRestoredTickets((current) =>
          current.some((item) => item.id === ticket.id)
            ? current
            : [...current, ticket],
        );
      } else {
        setRestoredTickets((current) =>
          current.filter((item) => item.id !== ticket.id),
        );
      }
      setUndone((current) => (current?.id === ticket.id ? null : current));
      if (ownsUndo) {
        focusUndo.current = false;
        chipFocusId.current = ticket.id;
      }
    } else {
      setRestoredTickets((current) =>
        current.filter((item) => item.id !== ticket.id),
      );
      setHiddenIds((current) =>
        current.includes(ticket.id) ? current : [...current, ticket.id],
      );
      if (ownsUndo) {
        chipFocusId.current = null;
        focusUndo.current = true;
        setUndone(ticket);
      }
    }
    setError(reason instanceof Error ? reason.message : fallbackMessage);
  };

  const unlink = (ticket: SubAgentLinkedTicket) => {
    setError(null);
    const stripSeq = ++undoOwnerSeq.current;
    setHiddenIds((current) =>
      current.includes(ticket.id) ? current : [...current, ticket.id],
    );
    setRestoredTickets((current) =>
      current.filter((item) => item.id !== ticket.id),
    );
    chipFocusId.current = null;
    focusUndo.current = true;
    setUndone(ticket);
    return enqueueLinkWrite(ticket.id, false, (reason, confirmed) =>
      reconcileRollback(
        ticket,
        confirmed,
        stripSeq,
        reason,
        `Couldn't unlink ${ticket.reference}.`,
      ),
    );
  };

  const undo = (ticket: SubAgentLinkedTicket) => {
    setError(null);
    const stripSeq = ++undoOwnerSeq.current;
    setHiddenIds((current) => current.filter((id) => id !== ticket.id));
    if (!latestTickets.current.some((item) => item.id === ticket.id)) {
      setRestoredTickets((current) =>
        current.some((item) => item.id === ticket.id)
          ? current
          : [...current, ticket],
      );
    }
    setUndone(null);
    focusUndo.current = false;
    chipFocusId.current = ticket.id;
    return enqueueLinkWrite(ticket.id, true, (reason, confirmed) =>
      reconcileRollback(
        ticket,
        confirmed,
        stripSeq,
        reason,
        `Couldn't restore link to ${ticket.reference}.`,
      ),
    );
  };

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
          <div className="chat-subagent-undo" role="status">
            <span>
              Removed the link to <Reference>{undone.reference}</Reference> ·
              Auto-relink suppressed
            </span>
            <Button
              ref={undoButton}
              variant="ghost"
              size="xs"
              aria-label={`Undo removing link to ${undone.reference}`}
              onClick={() => void undo(undone)}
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
 * A sub-agent's read-only view, in the Chat's pane: its brief, then its work in
 * the turn's own parts, then how it ended. It has no composer. Its tray holds
 * only what there is to act on (requests, another agent that needs you, Stop),
 * which later slices fill; with none there is no tray. Back (the crumb, Cmd+[ or
 * Esc when nothing else has the key) never stops anything.
 */
export function SubAgentView({
  view,
  items,
  actions,
  historyControl,
  historyStart,
  tray,
}: {
  view: SubAgentViewData;
  items: TranscriptItem[];
  actions: TranscriptActions;
  historyControl?: ReactNode;
  historyStart: number | null;
  tray?: ReactNode;
}) {
  const { chat, agent } = view;
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const [scrolled, setScrolled] = useState(false);
  const { root, content, marker, following, reading, follow, onScroll } =
    useTranscriptScroll(`${chat.id}/${agent.id}`, { historyStart });
  const ownRequest = items.find(
    (item): item is PendingRequest =>
      item.kind === "request" &&
      item.state === "pending" &&
      item.owner === agent.id,
  );
  const ending = view.ending && endingWords(view.ending, chat.harness.name);
  return (
    <OverlayBoundary element={body}>
      <div ref={setBody} className="chat-body">
        <SubAgentLinkedTickets
          key={`${chat.id}:${agent.id}`}
          chatId={chat.id}
          agentId={agent.native_id ?? agent.id}
          tickets={agent.linked_tickets ?? []}
          scrolled={scrolled}
        />
        <div className="chat-reading">
          <ReadingContext value={reading}>
            <div
              ref={root}
              className="chat-scroll"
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
          <JumpToLatest shown={!following} onJump={() => follow()} />
        </div>
        <div className="chat-dock">
          <div className="sr-only" aria-live="polite">
            {ownRequest
              ? requestLabel(ownRequest, undefined, agent.title)
              : turnStatus(
                  chat,
                  items.filter((item) => item.owner === agent.id),
                )}
          </div>
          {tray}
        </div>
      </div>
    </OverlayBoundary>
  );
}
