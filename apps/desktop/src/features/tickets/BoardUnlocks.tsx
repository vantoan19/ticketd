import { memo } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Disclosure } from "@/components/ui/disclosure";
import { PaneHeaderButton } from "@/components/ui/list-header";
import {
  Popover,
  PopoverContent,
  PopoverDescription,
  PopoverHeader,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Reference } from "@/components/ui/reference";
import type { BrowseTicket, Ticket } from "@/lib/api/client";
import { isFullTicket, readiness } from "./ticket-row";
import type { BoardColumn } from "./useTicketBoard";

type Prerequisite = Ticket["prerequisites"][number];

export const BoardUnlocks = memo(function BoardUnlocks({
  columns,
  tickets: ticketsProp,
}: {
  columns?: BoardColumn[] | undefined;
  tickets?: BrowseTicket[] | undefined;
}) {
  const tickets = columns
    ? columns.flatMap((column) => column.tickets)
    : (ticketsProp ?? []);
  const loadedReferences = new Set(tickets.map(({ reference }) => reference));
  const groups = new Map<
    string,
    {
      prerequisite: Prerequisite;
      dependents: { ticket: BrowseTicket; remaining: number }[];
    }
  >();
  for (const ticket of tickets) {
    const state = readiness(ticket);
    if (state.kind !== "blocked") continue;
    const prerequisite = isFullTicket(ticket)
      ? ticket.prerequisites.find((item) => item.unresolved)
      : ticket.first_unresolved;
    if (!prerequisite) continue;
    const group = groups.get(prerequisite.reference) ?? {
      prerequisite,
      dependents: [],
    };
    group.dependents.push({ ticket, remaining: state.more });
    groups.set(prerequisite.reference, group);
  }
  if (!groups.size) return null;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <PaneHeaderButton
          icon={<DesktopIcon name="LockOpen" />}
          label="Unlocks"
        />
      </PopoverTrigger>
      <PopoverContent align="end" aria-label="Unlocks">
        <div className="board-unlocks-content q-scroll">
          <PopoverHeader>
            <PopoverTitle>Unlocks</PopoverTitle>
            <PopoverDescription>
              First unresolved prerequisite for each loaded blocked ticket.
            </PopoverDescription>
          </PopoverHeader>
          {[...groups.values()].map(({ prerequisite, dependents }) => {
            const column = columns?.find(
              ({ status }) => status === prerequisite.status,
            );
            const loaded = loadedReferences.has(prerequisite.reference);
            const note = prerequisite.trashed
              ? "In Trash"
              : loaded
                ? null
                : column?.current && !column.hasNextPage && !column.loading
                  ? "Outside the current Board results"
                  : columns
                    ? "Not among the loaded cards"
                    : "Not among the loaded tickets";
            return (
              <div key={prerequisite.reference}>
                <Disclosure
                  variant="caption"
                  label={
                    <>
                      <Reference>{prerequisite.reference}</Reference>{" "}
                      {prerequisite.title}
                    </>
                  }
                  count={dependents.length}
                >
                  <ul className="board-unlocks-dependents">
                    {dependents.map(({ ticket, remaining }) => (
                      <li key={ticket.id}>
                        <Reference>{ticket.reference}</Reference> {ticket.title}
                        {remaining > 0 && (
                          <PopoverDescription>
                            {remaining === 1
                              ? "1 other prerequisite remains"
                              : `${remaining} other prerequisites remain`}
                          </PopoverDescription>
                        )}
                      </li>
                    ))}
                  </ul>
                </Disclosure>
                {note && <PopoverDescription>{note}</PopoverDescription>}
              </div>
            );
          })}
        </div>
      </PopoverContent>
    </Popover>
  );
});
