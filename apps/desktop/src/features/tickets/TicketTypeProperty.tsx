import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { TicketType } from "@/lib/api/ticket-types";
import { RailRow } from "./RailSection";
import { TicketPropertyChoices } from "./TicketCommandPicker";
import { useOpenTicket } from "./open-ticket";
import { ticketTypeChoices } from "./ticket-type-choices";
import { useTicketTypeChange } from "./use-ticket-type-change";

export function TicketTypeProperty({
  types,
  rail,
}: {
  types: TicketType[];
  rail: boolean;
}) {
  const { record } = useOpenTicket();
  const { blocked, pending, choose } = useTicketTypeChange(record);
  const [open, setOpen] = useState(false);
  const type = record.ticket_type;
  const name = type?.name ?? "No type";
  const options = ticketTypeChoices(types);

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <RailRow
          {...(rail && { className: "ticket-rail-field" })}
          aria-label={`Type: ${name}`}
          disabled={record.trashed || blocked}
          aria-busy={pending || undefined}
          readOnly={record.trashed}
          trailing={
            rail &&
            !record.trashed && <DesktopIcon name="ChevronDown" size={12} />
          }
        >
          {type ? <TicketTypeMark type={type} /> : name}
        </RailRow>
      </PopoverTrigger>
      <PopoverContent
        variant="constrained-list"
        align="start"
        data-choices=""
        aria-label="Type choices"
      >
        <TicketPropertyChoices
          scope="Type"
          options={options}
          selected={type?.id ?? ""}
          disabled={pending || record.trashed || blocked}
          onSelect={(value) => {
            setOpen(false);
            const option = options.find((item) => item.value === value);
            if (option) choose(option.value, option.label);
          }}
        />
      </PopoverContent>
    </Popover>
  );
}
