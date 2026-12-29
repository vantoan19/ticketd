import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Tooltip } from "@/components/ui/tooltip";
import type { FieldValue, ProjectField } from "@/lib/api/client";
import { FIELD_ICONS, optionPill } from "./field-look";
import { cardFields, fieldWords, formatDay } from "./fields";
import { TicketTagPill } from "./TicketTagPill";
import "./fields.css";

export function CardValue({ field }: { field: FieldValue }) {
  const { type, value, name } = field;
  if (Array.isArray(value))
    return value[0] && <TicketTagPill tag={optionPill(value[0])} />;
  if (typeof value === "object")
    return <TicketTagPill tag={optionPill(value)} />;
  // A number and a tick say little without their names.
  if (type === "number")
    return (
      <>
        <span className="card-field-name">{name}</span>
        {fieldWords(field)}
      </>
    );
  return (
    <>
      <DesktopIcon
        name={type === "checkbox" ? "SquareCheck" : FIELD_ICONS[type]}
        size={type === "checkbox" ? 13 : 14}
      />
      <span>{type === "checkbox" ? name : fieldWords(field)}</span>
    </>
  );
}

/** What a Project shows on its cards: one line, two values, then how many more. */
export function CardFields({
  fields,
  ticket,
}: {
  fields: readonly ProjectField[];
  ticket: { fields?: readonly FieldValue[] | undefined };
}) {
  const values = cardFields(fields, ticket);
  if (!values.length) return null;
  return (
    <span className="board-card-fields">
      {values.slice(0, 2).map((field) => (
        <Tooltip
          key={field.id}
          content={`${field.name}: ${field.type === "date" ? formatDay(field.value as string, { weekday: true }) : fieldWords(field)}`}
        >
          <span className="card-field">
            <CardValue field={field} />
          </span>
        </Tooltip>
      ))}
      {values.length > 2 && (
        <span className="card-field-more">+{values.length - 2}</span>
      )}
    </span>
  );
}
