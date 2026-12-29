import { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import type { BrowseTicket, Ticket } from "@/lib/api/client";
import { mergeTicketPreservingSummary } from "./ticket-workspace-reads";

type Placement = { status: string; index: number; ticket: BrowseTicket };

const ticketIdentity = new WeakMap<Ticket, number>();
let nextTicketIdentity = 1;
function identityOf(ticket: Ticket | null | undefined): number {
  if (!ticket) return 0;
  let id = ticketIdentity.get(ticket);
  if (id === undefined) {
    id = nextTicketIdentity++;
    ticketIdentity.set(ticket, id);
  }
  return id;
}

function sameHeld(
  a: ReadonlyMap<string, Placement>,
  b: ReadonlyMap<string, Placement>,
): boolean {
  if (a.size !== b.size) return false;
  for (const [id, placement] of a) {
    const other = b.get(id);
    if (
      !other ||
      other.status !== placement.status ||
      other.index !== placement.index ||
      other.ticket !== placement.ticket
    )
      return false;
  }
  return true;
}

const time = (ticket: BrowseTicket) => {
  const at = ticket.updated_at ? Date.parse(ticket.updated_at) : NaN;
  return Number.isNaN(at) ? 0 : at;
};

/**
 * Keep the ledger's reading position while the saved properties update. A row
 * the list dropped shows the newest copy of its Ticket known (`known`, which
 * peeks at the Ticket reads: the open Ticket's page, or the Ticket a write
 * returned), when it is strictly newer than the list's copy (compared as
 * times), and otherwise the list's copy. On a tie the list's copy wins: tags
 * and availability do not move `updated_at`, and a cached copy of a Ticket
 * nobody views may never have been read again. A full read includes the current
 * eligible progress, including when a work start is the latest Activity.
 *
 * `watching` is the open Ticket when its row is held and dropped: the one
 * reference whose changes the list has to follow to keep that row current.
 */
export function useStickyRows(
  tickets: BrowseTicket[],
  selected: string | null,
  known: (reference: string) => Ticket | null | undefined,
  bulkSelection: string[],
  scopeKey: string,
) {
  const [previousScope, setPreviousScope] = useState(scopeKey);
  const [allowMissing, setAllowMissing] = useState(true);
  const focused = useRef<string | null>(null);
  const [source, setSource] = useState(tickets);
  const [held, setHeld] = useState(new Map<string, Placement>());
  const [arrivals, setArrivals] = useState(new Set<string>());
  const [previousSelected, setPreviousSelected] = useState(selected);
  const newest = (listed: BrowseTicket): BrowseTicket => {
    const copy = known(listed.reference);
    if (!copy || time(copy) <= time(listed)) return listed;
    return mergeTicketPreservingSummary(listed, copy);
  };
  const wake = useRef<() => void>(() => {});
  // Pointing at a row re-renders nothing: the row under the pointer is read
  // only when the list changes beneath it or a held row is released.
  const hovered = useRef<string | null>(null);
  const interacting = useRef(new Set<string>());
  useEffect(() => {
    interacting.current = new Set(
      [selected, ...bulkSelection].filter(
        (reference): reference is string => reference !== null,
      ),
    );
  }, [selected, bulkSelection]);
  const release = () => {
    if (held.size === 0) return;
    setHeld((previous) => {
      if (previous.size) setArrivals(new Set(previous.keys()));
      return previous.size ? new Map() : previous;
    });
  };
  if (previousScope !== scopeKey) {
    setPreviousScope(scopeKey);
    setAllowMissing(false);
    if (held.size) setHeld(new Map());
  }
  if (previousSelected !== selected) {
    setAllowMissing(true);
    setPreviousSelected(selected);
    if (held.size && selected !== null) {
      setArrivals(new Set(held.keys()));
      setHeld(new Map());
    }
  }
  if (source !== tickets) {
    const next = new Map(
      (previousSelected === selected || selected === null) &&
        previousScope === scopeKey
        ? held
        : undefined,
    );
    const bulkSet = bulkSelection.length > 0 ? new Set(bulkSelection) : null;
    let ticketsById: Map<string, BrowseTicket> | null = null;
    // Read the rows under the pointer and focus only when the Ticket data changes.
    // eslint-disable-next-line react-hooks/refs
    source.forEach((before, index) => {
      if (
        before.reference !== selected &&
        before.reference !== focused.current &&
        before.id !== hovered.current &&
        !bulkSet?.has(before.reference)
      )
        return;
      ticketsById ??= new Map(tickets.map((ticket) => [ticket.id, ticket]));
      const listed = ticketsById.get(before.id);
      const after = listed ?? newest(before);
      if (
        !next.has(before.id) &&
        ((!listed && allowMissing && previousScope === scopeKey) ||
          (after &&
            (before.status !== after.status ||
              before.project_status?.id !== after.project_status?.id ||
              before.plan_id !== after.plan_id ||
              before.project_id !== after.project_id)))
      )
        next.set(before.id, { status: before.status, index, ticket: before });
    });
    setSource(tickets);
    if (!sameHeld(held, next)) setHeld(next);
  }
  // A picker temporarily owns focus. It is part of the row's interaction,
  // whereas moving to another row or clicking elsewhere ends that interaction.
  const interact = useEffectEvent((event: Event) => {
    const target = event.target;
    // Disabled or unmounted controls can send focus to body without the
    // person leaving the interaction. Only an actual destination releases it.
    if (
      !(target instanceof Element) ||
      (event.type === "focusin" &&
        (target === document.body || target === document.documentElement))
    )
      return;
    const row =
      target.closest<HTMLElement>("[data-ticket-reference]") ??
      target
        .closest(".ticket-rows > li")
        ?.querySelector<HTMLElement>("[data-ticket-reference]");
    if (row) {
      if (!allowMissing) setAllowMissing(true);
      const reference = row.dataset.ticketReference ?? null;
      if (reference !== focused.current) release();
      focused.current = reference;
    } else if (
      target.closest(".bulk-controls") &&
      !target.closest('[aria-label="Clear selection"]')
    ) {
      // The bulk bar and its pickers still act on the held selection.
      if (!allowMissing) setAllowMissing(true);
    } else if (target.closest(".ticket-detail")) {
      if (!allowMissing) setAllowMissing(true);
    } else if (
      !target.closest(
        '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], [data-slot="popover-content"]',
      ) &&
      !target.closest(".ticket-detail")
    ) {
      focused.current = null;
      release();
    }
  });
  useEffect(() => {
    document.addEventListener("focusin", interact);
    document.addEventListener("click", interact);
    return () => {
      document.removeEventListener("focusin", interact);
      document.removeEventListener("click", interact);
    };
  }, []);
  const pending = [...held.keys()].join(",");
  useEffect(() => {
    if (!pending) return;
    let timeout = 0;
    let lastInput = Date.now();
    const check = () => {
      window.clearTimeout(timeout);
      const remaining = 3000 - (Date.now() - lastInput);
      if (remaining > 0) timeout = window.setTimeout(check, remaining);
      else {
        setHeld((previous) => {
          const next = new Map(previous);
          const released = new Set<string>();
          for (const [id, placement] of previous) {
            if (
              id === hovered.current ||
              placement.ticket.reference === focused.current ||
              interacting.current.has(placement.ticket.reference)
            )
              continue;
            next.delete(id);
            released.add(id);
          }
          if (!released.size) return previous;
          setArrivals(released);
          return next;
        });
      }
    };
    wake.current = check;
    const schedule = () => {
      lastInput = Date.now();
      check();
    };
    schedule();
    document.addEventListener("keydown", schedule);
    document.addEventListener("pointerdown", schedule);
    document.addEventListener("pointermove", schedule);
    return () => {
      window.clearTimeout(timeout);
      wake.current = () => {};
      document.removeEventListener("keydown", schedule);
      document.removeEventListener("pointerdown", schedule);
      document.removeEventListener("pointermove", schedule);
    };
  }, [pending]);
  useEffect(() => {
    if (!arrivals.size) return;
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const clear = () => {
      if (media.matches) setArrivals(new Set());
    };
    // Reduced motion has no animationend; clear the state as well as the CSS.
    const timeout = window.setTimeout(clear, 0);
    media.addEventListener("change", clear);
    return () => {
      window.clearTimeout(timeout);
      media.removeEventListener("change", clear);
    };
  }, [arrivals]);
  const heldKnownKey =
    held.size === 0
      ? ""
      : [...held.values()]
          .map((placement) => identityOf(known(placement.ticket.reference)))
          .join(",");
  const displayed = useMemo(() => {
    if (held.size === 0) return tickets;
    void heldKnownKey;
    const next = [...tickets];
    for (const [id, placement] of held) {
      const index = next.findIndex((ticket) => ticket.id === id);
      const copy = known(placement.ticket.reference);
      const ticket =
        index < 0
          ? !copy || time(copy) <= time(placement.ticket)
            ? placement.ticket
            : mergeTicketPreservingSummary(placement.ticket, copy)
          : next.splice(index, 1)[0]!;
      next.splice(Math.min(placement.index, next.length), 0, ticket);
    }
    return next;
  }, [tickets, held, known, heldKnownKey]);
  const watching =
    selected !== null &&
    [...held].some(
      ([id, placement]) =>
        placement.ticket.reference === selected &&
        !tickets.some((ticket) => ticket.id === id),
    )
      ? selected
      : null;
  return {
    tickets: displayed,
    watching,
    /** The kind a row is placed under: a held one keeps it. */
    status: (ticket: BrowseTicket) =>
      held.get(ticket.id)?.status ?? ticket.status,
    /** The row as it is placed: a held one keeps its group. */
    placed: (ticket: BrowseTicket) => held.get(ticket.id)?.ticket ?? ticket,
    arrivals,
    onArrivalEnd: (id: string) =>
      setArrivals(
        (previous) => new Set([...previous].filter((item) => item !== id)),
      ),
    onPointerEnter: (id: string) => {
      hovered.current = id;
    },
    onPointerLeave: () => {
      hovered.current = null;
      wake.current();
    },
  };
}
