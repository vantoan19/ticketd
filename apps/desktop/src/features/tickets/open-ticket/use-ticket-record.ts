import type { Ticket } from "@/lib/api/client";
import type { FailureDescription } from "@/lib/api/describe-failure";
import {
  skip,
  ticketRead,
  useKnown,
  useRead,
  withCurrent,
} from "@/lib/workspace-reads";

export type TicketState = {
  /** The Ticket; null when it no longer exists; undefined until it is known. */
  value: Ticket | null | undefined;
  failure: FailureDescription | null;
  retry(): Promise<void>;
  /** Whether `value` is as current as the last change. */
  readonly current: boolean;
};

/**
 * One Ticket by reference without pulling in Open Ticket section parts.
 * Every caller naming the same Ticket shares one read; with no reference it
 * reads nothing.
 */
export function useTicketRecord(reference: string | null): TicketState {
  const state = useRead(ticketRead, reference ?? skip);
  return withCurrent(
    {
      value: state.value,
      failure: state.failure,
      retry: state.retry,
    },
    () => state.current,
  );
}

/**
 * A peek at the newest copy known of a Ticket, for a row that is not the open
 * one: `known(reference)` is the record, null when the Ticket is gone, and
 * undefined when none was read. It reads what is cached now, starts no read and
 * does not re-render the caller when the copy changes: ask again where it is
 * needed (a render that happens anyway, or an event handler). The function is
 * stable.
 */
export function useKnownTicket(): (
  reference: string,
) => Ticket | null | undefined {
  return useKnown(ticketRead);
}
