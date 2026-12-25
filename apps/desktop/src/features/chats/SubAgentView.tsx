import {
  useCallback,
  useContext,
  useEffect,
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
import {
  getLinkWriteRegistry,
  subscribeSubAgentLinkReconcile,
  syncSubAgentLinkWorkspaceGeneration,
} from "@/features/chats/sub-agent-link-writes";
import { endingWords } from "@/features/chats/sub-agent-words";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
import { useChatRequests } from "@/features/chats/use-chats";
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
        {agent.steps_count !== undefined && (
          <li>{plural(agent.steps_count, "step")}</li>
        )}
        {agent.files_changed !== undefined && agent.files_changed > 0 && (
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

type UndoBannerState = {
  ticket: SubAgentLinkedTicket;
  confirmed: boolean;
};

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
  const client = useChatClient();
  const registry = getLinkWriteRegistry(client);
  const openTicket = useContext(TicketNavigation);
  const beside = useContext(BesideTicket);
  const [hiddenIds, setHiddenIds] = useState<string[]>([]);
  const [restoredTickets, setRestoredTickets] = useState<
    SubAgentLinkedTicket[]
  >([]);
  const [undone, setUndone] = useState<UndoBannerState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const undoButton = useRef<HTMLButtonElement>(null);
  const undoBanner = useRef<HTMLDivElement>(null);
  const chipNodes = useRef(new Map<string, HTMLSpanElement>());
  const chipButtons = useRef(new Map<string, HTMLButtonElement>());
  const chipFocusId = useRef<string | null>(null);
  const focusUndo = useRef(false);
  const fallbackFocus = useRef(false);
  const undoOwnerSeq = useRef(0);
  const latestTickets = useRef(tickets);
  const prevSnapshotIds = useRef(new Set(tickets.map((ticket) => ticket.id)));
  const mounted = useRef(true);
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
      current.filter(
        (id) =>
          registry.pendingPresent.get(keyFor(id)) === false ||
          (currentIds.includes(id) && !addedIds.includes(id)),
      ),
    );
    setRestoredTickets((current) =>
      current.filter(
        (item) =>
          !currentIds.includes(item.id) || registry.chains.has(keyFor(item.id)),
      ),
    );
    if (undone && undone.confirmed && addedIds.includes(undone.ticket.id)) {
      setUndone(null);
    }
  }

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(
    () =>
      subscribeSubAgentLinkReconcile(client, () => {
        setHiddenIds([]);
        setRestoredTickets([]);
        setUndone(null);
        chipFocusId.current = null;
        focusUndo.current = false;
        fallbackFocus.current = false;
      }),
    [client],
  );

  useEffect(() => {
    latestTickets.current = tickets;
    const presentSet = new Set(tickets.map((ticket) => ticket.id));
    const prefix = `${chatId}:${agentId}:`;
    for (const id of presentSet) {
      if (!prevSnapshotIds.current.has(id)) {
        registry.lastLocalCommitted.delete(`${prefix}${id}`);
      }
    }
    for (const id of prevSnapshotIds.current) {
      if (!presentSet.has(id)) {
        registry.lastLocalCommitted.delete(`${prefix}${id}`);
      }
    }
    prevSnapshotIds.current = presentSet;
  }, [agentId, chatId, registry, tickets]);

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

  useLayoutEffect(() => {
    if (!fallbackFocus.current) return;
    fallbackFocus.current = false;
    if (undoButton.current) {
      undoButton.current.focus();
      return;
    }
    const nextChip = chipButtons.current.values().next().value;
    if (nextChip) {
      nextChip.focus();
      return;
    }
    onFocusFallback?.();
  }, [error, onFocusFallback, undone, visibleTickets]);

  if (visibleTickets.length === 0 && !undone && !error) return null;

  const enqueueLinkWrite = (
    ticketId: string,
    present: boolean,
    onSuccess: () => void,
    onError: (reason: unknown, confirmed: boolean) => void,
  ) => {
    const key = keyFor(ticketId);
    const writeGeneration = registry.generation;
    const seq = (registry.seqs.get(key) ?? 0) + 1;
    registry.seqs.set(key, seq);
    registry.pendingPresent.set(key, present);
    const isCurrentWrite = () =>
      mounted.current &&
      registry.generation === writeGeneration &&
      registry.seqs.get(key) === seq;
    const run = async () => {
      if (registry.generation !== writeGeneration) return;
      try {
        await client.setSubAgentTicketLink(chatId, agentId, ticketId, present);
        if (registry.generation !== writeGeneration) return;
        registry.lastLocalCommitted.set(key, present);
        if (isCurrentWrite()) {
          onSuccess();
        }
      } catch (reason) {
        if (isCurrentWrite()) {
          const confirmed =
            registry.lastLocalCommitted.get(key) ??
            latestTickets.current.some((item) => item.id === ticketId);
          onError(reason, confirmed);
        }
      }
    };
    const previous = registry.chains.get(key);
    const next = (
      previous ? previous.catch(() => undefined).then(run) : run()
    ).finally(() => {
      if (
        registry.generation === writeGeneration &&
        registry.chains.get(key) === next
      ) {
        registry.chains.delete(key);
        registry.pendingPresent.delete(key);
        registry.lastLocalCommitted.delete(key);
        if (
          mounted.current &&
          latestTickets.current.some((item) => item.id === ticketId)
        ) {
          setRestoredTickets((current) =>
            current.filter((item) => item.id !== ticketId),
          );
        }
      }
    });
    registry.chains.set(key, next);
    return next;
  };

  const reconcileRollback = (
    ticket: SubAgentLinkedTicket,
    action: "unlink" | "undo",
    confirmed: boolean,
    stripSeq: number,
    reason: unknown,
    fallbackMessage: string,
  ) => {
    const ownsUndo = undoOwnerSeq.current === stripSeq;
    const active = document.activeElement;
    if (confirmed) {
      const displaced =
        ownsUndo &&
        (focusUndo.current ||
          (undoBanner.current !== null && undoBanner.current.contains(active)));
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
      setUndone((current) =>
        current?.ticket.id === ticket.id ? null : current,
      );
      if (ownsUndo) {
        focusUndo.current = false;
      }
      if (displaced) {
        chipFocusId.current = ticket.id;
      }
    } else {
      const chipNode = chipNodes.current.get(ticket.id);
      const chipDisplaced =
        chipFocusId.current === ticket.id ||
        (chipNode !== undefined && chipNode.contains(active));
      const bannerDisplaced =
        ownsUndo &&
        (focusUndo.current ||
          (undoBanner.current !== null && undoBanner.current.contains(active)));
      setRestoredTickets((current) =>
        current.filter((item) => item.id !== ticket.id),
      );
      setHiddenIds((current) =>
        current.includes(ticket.id) ? current : [...current, ticket.id],
      );
      if (chipFocusId.current === ticket.id) {
        chipFocusId.current = null;
      }
      if (action === "undo") {
        if (ownsUndo) {
          focusUndo.current = chipDisplaced || bannerDisplaced;
          setUndone({ ticket, confirmed: true });
        } else if (chipDisplaced) {
          fallbackFocus.current = true;
        }
      } else {
        setUndone((current) =>
          current?.ticket.id === ticket.id ? null : current,
        );
        if (ownsUndo) {
          focusUndo.current = false;
        }
        if (chipDisplaced || bannerDisplaced) {
          fallbackFocus.current = true;
        }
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
    setUndone({ ticket, confirmed: false });
    return enqueueLinkWrite(
      ticket.id,
      false,
      () => {
        if (undoOwnerSeq.current === stripSeq) {
          setUndone((current) =>
            current && current.ticket.id === ticket.id
              ? { ...current, confirmed: true }
              : current,
          );
        }
      },
      (reason, confirmed) =>
        reconcileRollback(
          ticket,
          "unlink",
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
    const writePending = registry.chains.has(keyFor(ticket.id));
    setHiddenIds((current) => current.filter((id) => id !== ticket.id));
    if (
      writePending ||
      !latestTickets.current.some((item) => item.id === ticket.id)
    ) {
      setRestoredTickets((current) =>
        current.some((item) => item.id === ticket.id)
          ? current
          : [...current, ticket],
      );
    }
    setUndone(null);
    focusUndo.current = false;
    chipFocusId.current = ticket.id;
    return enqueueLinkWrite(
      ticket.id,
      true,
      () => {
        if (latestTickets.current.some((item) => item.id === ticket.id)) {
          setRestoredTickets((current) =>
            current.filter((item) => item.id !== ticket.id),
          );
        }
      },
      (reason, confirmed) =>
        reconcileRollback(
          ticket,
          "undo",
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
  const { workspaceGeneration = 0 } = useChatRequests();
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
