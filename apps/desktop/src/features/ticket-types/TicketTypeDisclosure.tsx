import { Tooltip } from "@/components/ui/tooltip";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import type { TicketTypeRef } from "@/lib/api/ticket-types";
import "./ticket-type-mark.css";

export function TicketTypeDisclosure({
  type,
  description,
  glyphSize,
  keyboard = true,
  decorative = false,
}: {
  type: TicketTypeRef;
  description?: string | undefined;
  glyphSize?: 15;
  keyboard?: boolean;
  decorative?: boolean;
}) {
  const glyph = (
    <TagChoiceIcon
      size="ledger"
      color={type.color}
      icon={type.icon ? { kind: "builtin", glyph: type.icon } : null}
      glyphSize={glyphSize}
    />
  );
  if (decorative) {
    return (
      <span
        className="ticket-tag-icon-only"
        data-ticket-type-mark=""
        aria-hidden
      >
        {glyph}
      </span>
    );
  }
  return (
    <Tooltip
      content={
        description ? (
          <>
            {type.name}
            <br />
            {description}
          </>
        ) : (
          type.name
        )
      }
      openOnPress
    >
      <button
        type="button"
        className="ticket-tag-icon-only"
        data-ticket-type-mark=""
        aria-label={`Ticket type, ${type.name}`}
        aria-description={description || undefined}
        tabIndex={keyboard ? 0 : -1}
      >
        {glyph}
      </button>
    </Tooltip>
  );
}
