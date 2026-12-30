/** A field's value and a ticket type, drawn the way the ticket draws them. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { tagGlyphIcon } from "@/features/settings/tags/tag-glyph-icon";
import { AssignedFace } from "@/features/tickets/AssignedFace";
import { FIELD_ICONS, optionPill } from "@/features/tickets/field-look";
import "@/features/tickets/fields.css";
import { fieldWords } from "@/features/tickets/fields";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { TicketTagPill } from "@/features/tickets/TicketTagPill";
import type { AssignedAgent, FieldValue } from "@/lib/api/client";
import type { TicketTag } from "@/lib/api/ticket-tag-groups";

/** What a row shows for a field: a value, or the Agent. */
export type Shown =
  | FieldValue
  | { type: "agent"; agent: AssignedAgent | undefined }
  | { type: "single" | "multiple"; value: undefined };

export function ShownValue({
  shown,
  plain = false,
}: {
  shown: Shown;
  /** A tile has its type's icon already. */
  plain?: boolean;
}) {
  if ("agent" in shown)
    return shown.agent ? (
      <>
        <AssignedFace agent={shown.agent} />
        <span className="truncate">{shown.agent.name}</span>
      </>
    ) : (
      <span className="wf-muted">Empty</span>
    );
  const { type, value } = shown;
  if (value === undefined || (Array.isArray(value) && !value.length))
    return <span className="wf-muted">No options yet</span>;
  if (type === "checkbox")
    return (
      <>
        <span className="field-check" data-on="">
          <DesktopIcon name="Check" size={12} />
        </span>
        Yes
      </>
    );
  if (Array.isArray(value))
    return (
      <span className="ticket-context-tags">
        {value.map((option) => (
          <TicketTagPill
            key={option.id}
            tag={optionPill(option)}
            size="property"
          />
        ))}
      </span>
    );
  if (typeof value === "object")
    return (
      <>
        <TagChoiceIcon color={value.color} size="picker" />
        <span className="truncate">{value.name}</span>
      </>
    );
  return (
    <>
      {!plain && <DesktopIcon name={FIELD_ICONS[type]} size={14} />}
      <span className="truncate">{fieldWords(shown)}</span>
    </>
  );
}

/** The ticket types a field is for, by name. */
export function TypeNames({
  names,
  types,
}: {
  names: readonly string[];
  types: readonly TicketTag[];
}) {
  const icon =
    names.length === 1
      ? types.find(({ name }) => name === names[0])?.icon
      : null;
  const glyph = icon?.kind === "builtin" ? tagGlyphIcon(icon.glyph) : undefined;
  return (
    <>
      {glyph && <DesktopIcon name={glyph} size={14} />}
      <span className="truncate">
        {names.length > 2 ? `${names.length} types` : names.join(", ")}
      </span>
    </>
  );
}
