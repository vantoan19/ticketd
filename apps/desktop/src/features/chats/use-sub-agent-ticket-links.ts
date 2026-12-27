import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  useChatClient,
  type SubAgentLinkedTicket,
} from "@/features/chats/client";
import {
  getLinkWriteRegistry,
  subscribeSubAgentLinkReconcile,
} from "@/features/chats/sub-agent-link-writes";

export type SubAgentUndoBannerState = {
  ticket: SubAgentLinkedTicket;
  confirmed: boolean;
};

/**
 * Optimistic, serialized unlink/Undo state for a sub-agent's linked Tickets.
 * Shared by the sub-agent view strip and sub-agent Details so auto-relink
 * suppression, rollback focus recovery, and Workspace drains stay identical.
 */
export function useSubAgentTicketLinks({
  chatId,
  agentId,
  tickets,
  onFocusFallback,
}: {
  chatId: string;
  agentId: string;
  tickets: readonly SubAgentLinkedTicket[];
  onFocusFallback?: (() => void) | undefined;
}) {
  const client = useChatClient();
  const registry = getLinkWriteRegistry(client);
  const [hiddenIds, setHiddenIds] = useState<string[]>([]);
  const [restoredTickets, setRestoredTickets] = useState<
    SubAgentLinkedTicket[]
  >([]);
  const [undone, setUndone] = useState<SubAgentUndoBannerState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const undoButton = useRef<HTMLButtonElement>(null);
  const undoBanner = useRef<HTMLDivElement>(null);
  const chipNodes = useRef(new Map<string, HTMLElement>());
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

  return {
    visibleTickets,
    undone,
    error,
    undoButton,
    undoBanner,
    chipNodes,
    chipButtons,
    unlink,
    undo,
  };
}
