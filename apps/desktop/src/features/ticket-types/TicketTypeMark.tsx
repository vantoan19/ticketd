import "./ticket-type-mark.css";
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
    <span
      className="inline-flex min-w-0 items-center gap-1.5"
      data-ticket-type-mark=""
    >
      <TagChoiceIcon
        size="pill"
        color={type.color}
        icon={type.icon ? { kind: "builtin", glyph: type.icon } : null}
      />
      <span className={iconOnly ? "sr-only" : "truncate"}>{type.name}</span>
    </span>
  );
}
