import { memo, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeaderButton } from "@/components/ui/list-header";
import {
  Popover,
  PopoverContent,
  PopoverDescription,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import type { BrowseTicket, Ticket } from "@/lib/api/client";
import { isFullTicket, readiness } from "./ticket-row";
import type { BoardColumn } from "./useTicketBoard";

type Prerequisite = Ticket["prerequisites"][number];

export const BoardUnlocks = memo(function BoardUnlocks({
  columns,
  tickets: ticketsProp,
  onOpen,
  unknown = false,
}: {
  /** The tickets are still loading or could not be read. */
  unknown?: boolean;
  onOpen: (reference: string) => void;
  columns?: BoardColumn[] | undefined;
  tickets?: BrowseTicket[] | undefined;
}) {
  const [open, setOpen] = useState(false);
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
  if (!groups.size && !unknown) return null;
  const openTicket = (reference: string) => {
    setOpen(false);
    // The popover returns focus to its button before the ticket takes it.
    requestAnimationFrame(() => onOpen(reference));
  };

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <PaneHeaderButton
          data-unlocks=""
          icon={<DesktopIcon name="Waypoints" />}
          label="Unlocks"
        />
      </PopoverTrigger>
      <PopoverContent
        align="end"
        aria-label="What this work unlocks"
        className="w-92.5"
      >
        <div className="board-unlocks-content q-scroll">
          <PopoverTitle>Unlocks</PopoverTitle>
          <PopoverDescription>
            {groups.size
              ? "Finish the first ticket to unblock the next."
              : "Blocked tickets appear here once they load."}
          </PopoverDescription>
          {[...groups.values()].map(({ prerequisite, dependents }) => (
            <ul key={prerequisite.reference} className="board-unlocks-group">
              <li>
                <UnlockRow
                  icon="LockOpen"
                  reference={prerequisite.reference}
                  detail={[
                    prerequisite.status,
                    prerequisite.trashed
                      ? "In Trash"
                      : !loadedReferences.has(prerequisite.reference) &&
                        "Outside this view",
                  ]}
                  title={prerequisite.title}
                  onOpen={openTicket}
                />
              </li>
              {dependents.map(({ ticket, remaining }) => (
                <li key={ticket.id}>
                  <UnlockRow
                    icon="ArrowRight"
                    reference={ticket.reference}
                    detail={[
                      ticket.status,
                      remaining === 1 && "1 other prerequisite remains",
                      remaining > 1 &&
                        `${remaining} other prerequisites remain`,
                    ]}
                    title={ticket.title}
                    onOpen={openTicket}
                  />
                </li>
              ))}
            </ul>
          ))}
        </div>
      </PopoverContent>
    </Popover>
  );
});

function UnlockRow({
  icon,
  reference,
  detail,
  title,
  onOpen,
}: {
  icon: "LockOpen" | "ArrowRight";
  reference: string;
  detail: (string | false)[];
  title: string;
  onOpen: (reference: string) => void;
}) {
  return (
    <button
      type="button"
      className="board-unlocks-row"
      onClick={() => onOpen(reference)}
    >
      <DesktopIcon name={icon} />
      <span>
        <small>{[reference, ...detail].filter(Boolean).join(" · ")}</small>
        <strong>{title}</strong>
      </span>
      <DesktopIcon name="ArrowUpRight" />
    </button>
  );
}
