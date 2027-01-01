import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { Choice } from "@/components/ui/choice-list";
import type { TicketTypeRef } from "@/lib/api/ticket-type-ref";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";

export function ticketTypeChoices(types: readonly TicketTypeRef[]): Choice[] {
  return [
    ...types.map((type) => ({
      value: type.id,
      label: type.name,
      icon: (
        <span aria-hidden="true">
          <TicketTypeMark type={type} iconOnly />
        </span>
      ),
    })),
    {
      value: "",
      label: "No type",
      icon: <DesktopIcon name="X" size={14} />,
      synthetic: true,
    },
  ];
}

export function bulkTicketTypeMessage(count: number, choice: Choice) {
  const tickets = `${count} ${count === 1 ? "ticket" : "tickets"}`;
  return choice.value
    ? `Set ${tickets} to ${choice.label}`
    : `Cleared the type on ${tickets}`;
}
