import { skip, ticketRead, useRead, withCurrent } from "@/lib/workspace-reads";
import { usePart, type PartArgs, type PartName, type PartState } from "./parts";
import { useKnownTicket, type TicketState } from "./use-ticket-record";

export { useKnownTicket, type TicketState };

/**
 * One Ticket by reference, for chips and the header outside a page. Every
 * caller naming the same Ticket shares one read; with no reference it reads
 * nothing. `useTicket(reference, part, ...args)` serves a part of the Ticket.
 */
export function useTicket(reference: string | null): TicketState;
export function useTicket<Name extends PartName>(
  reference: string | null,
  part: Name,
  ...args: PartArgs<Name>
): PartState<Name>;
export function useTicket<Name extends PartName>(
  reference: string | null,
  part?: Name,
  ...args: PartArgs<Name>
): TicketState | PartState<Name> | undefined {
  const state = useRead(ticketRead, reference ?? skip);
  // A Ticket that is gone reads as null; parts are served only for a known one.
  const served = usePart(state.value ?? undefined, part, args);
  if (part !== undefined) return served;
  return withCurrent(
    {
      value: state.value,
      failure: state.failure,
      retry: state.retry,
    },
    () => state.current,
  );
}
