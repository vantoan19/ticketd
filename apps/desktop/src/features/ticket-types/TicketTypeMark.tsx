import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import type { TicketTypeRef } from "@/lib/api/ticket-types";

export function TicketTypeMark({
  type,
  iconOnly = false,
}: {
  type: TicketTypeRef;
  iconOnly?: boolean;
}) {
  return (
    <span className="inline-flex items-center gap-1.5">
      <TagChoiceIcon
        size="pill"
        color={type.color}
        icon={type.icon ? { kind: "builtin", glyph: type.icon } : null}
      />
      <span className={iconOnly ? "sr-only" : "truncate"}>{type.name}</span>
    </span>
  );
}
