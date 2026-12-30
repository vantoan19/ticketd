import { useId, useState, type ComponentProps, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenuCheckboxItem,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { AgentFace } from "@/features/agents/AgentFace";
import type { ProjectField } from "@/lib/api/client";
import { X } from "@/lib/icons";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { FIELD_ICONS } from "./field-look";
import { isDay } from "./fields";
import { parseDay, parseNumber } from "./fields-editor";
import { conditionLabel, type TicketFieldCondition } from "./field-views";
import { MonthGrid } from "./MonthGrid";
import "./agent-picker.css";
import "./fields.css";

type Asked = "before" | "after" | "at_least" | "at_most" | "contains";
const ASKS: Record<Asked, string> = {
  before: "Before…",
  after: "After…",
  at_least: "At least…",
  at_most: "At most…",
  contains: "Contains…",
};

const NUMBER = /^[+-]?(\d+(\.\d*)?|\.\d+)$/;

/** One field's submenu in the Filters menu. */
export function FieldFilterSub({
  field,
  conditions,
  onChange,
  agents,
  sub,
  onFocusOutside,
}: {
  field: ProjectField;
  conditions: TicketFieldCondition[];
  onChange: (conditions: TicketFieldCondition[]) => void;
  agents: readonly { id: string; name: string; avatar: string }[];
  sub: ComponentProps<typeof DropdownMenuSub>;
  onFocusOutside: ComponentProps<
    typeof DropdownMenuSubContent
  >["onFocusOutside"];
}) {
  const [asking, setAsking] = useState<Asked | null>(null);
  const [text, setText] = useState("");
  const [unread, setUnread] = useState(false);
  const reason = useId();
  const type_ = (next: string) => {
    setText(next);
    setUnread(false);
  };
  const type = field.type;
  const glyph = <DesktopIcon name={FIELD_ICONS[type]} size={14} />;
  const agentName = (id: string) =>
    agents.find((agent) => agent.id === id)?.name;
  const label = (condition: TicketFieldCondition) =>
    conditionLabel(field, condition, agentName);
  const labels = conditions.map(label).filter(Boolean);
  const item = (
    condition: TicketFieldCondition,
    name: string,
    icon: ReactNode,
  ) => {
    const same = (other: TicketFieldCondition) =>
      other.is === condition.is && other.value === condition.value;
    return (
      <DropdownMenuCheckboxItem
        key={`${condition.is}:${condition.value}`}
        checked={conditions.some(same)}
        onCheckedChange={(checked) =>
          onChange(
            checked
              ? [...conditions, condition]
              : conditions.filter((other) => !same(other)),
          )
        }
      >
        {icon}
        <span className="truncate">{name}</span>
      </DropdownMenuCheckboxItem>
    );
  };
  const plain = (is: TicketFieldCondition["is"], name: string, value = "") =>
    item({ is, value }, name, glyph);
  const choices: ReactNode[] =
    type === "date"
      ? [
          plain("this_week", "This week"),
          plain("next_week", "Next week"),
          plain("this_month", "This month"),
        ]
      : type === "checkbox"
        ? [plain("equals", "Yes", "true"), plain("equals", "No", "false")]
        : type === "single" || type === "multiple"
          ? field.options.map((option) =>
              item(
                { is: "equals", value: option.id },
                option.name,
                <TagChoiceIcon color={option.color} size="picker" />,
              ),
            )
          : type === "agent"
            ? agents.map((agent) =>
                item(
                  { is: "equals", value: agent.id },
                  agent.name,
                  "available" in agent && agent.available === false ? (
                    <span
                      className="agent-gone"
                      data-size={18}
                      aria-hidden="true"
                    >
                      <DesktopIcon name="Bot" size="inherit" />
                    </span>
                  ) : (
                    <AgentFace agent={agent} size={18} />
                  ),
                ),
              )
            : [];
  const asks: Asked[] =
    type === "date"
      ? ["before", "after"]
      : type === "number"
        ? ["at_least", "at_most"]
        : type === "text" || type === "link"
          ? ["contains"]
          : [];
  // What was typed or picked stays as a row, to be unchecked.
  const typed = conditions
    .filter(({ is }) => (asks as string[]).includes(is))
    .map((condition) => item(condition, label(condition), glyph));
  const answer = (value: string | null) => {
    if (value && asking)
      onChange([
        ...conditions.filter(({ is }) => is !== asking),
        { is: asking, value },
      ]);
    setAsking(null);
    type_("");
  };
  // What can't be read stays in the box, to be corrected.
  const submit = () => {
    const value =
      type === "date"
        ? parseDay(text)
        : type === "number"
          ? parseNumber(text)
          : text.trim() || null;
    if (value && type === "date" && !isDay(value)) setUnread(true);
    else if (value && type === "number" && !NUMBER.test(value)) setUnread(true);
    else answer(value);
  };
  const invalid = unread
    ? { "aria-invalid": true, "aria-describedby": reason }
    : {};
  const why = unread && (
    <p id={reason} className="filters-menu-unread" role="alert">
      {type === "date" ? "Not a day" : "Not a number"}
    </p>
  );
  return (
    <DropdownMenuSub
      {...sub}
      onOpenChange={(open) => {
        if (!open) setAsking(null);
        sub.onOpenChange?.(open);
      }}
    >
      <DropdownMenuSubTrigger>
        {glyph}
        <span className="truncate">{field.name}</span>
        {labels.length > 0 && (
          <span className="filters-menu-value">
            {labels.length === 1 ? labels[0] : labels.length}
          </span>
        )}
      </DropdownMenuSubTrigger>
      <DropdownMenuSubContent
        aria-label={field.name}
        // The box with its month needs more than the lists' height.
        className={asking ? undefined : "max-h-80"}
        onFocusOutside={onFocusOutside}
        // An input method's Escape only drops the word being composed.
        onEscapeKeyDown={(event) => event.isComposing && event.preventDefault()}
      >
        {asking ? (
          // The box owns its keys: typing must not jump between menu rows.
          <div
            className="filters-menu-ask"
            onKeyDown={(event) => {
              if (event.key !== "Escape" && event.key !== "Tab")
                event.stopPropagation();
            }}
          >
            {type === "date" ? (
              <MonthGrid
                value={null}
                text={text}
                onText={type_}
                invalid={invalid}
                reason={why}
                onSubmit={submit}
                onPick={answer}
              />
            ) : (
              <Input
                autoFocus
                aria-label={`${field.name}: ${ASKS[asking].slice(0, -1)}`}
                inputMode={type === "number" ? "decimal" : undefined}
                value={text}
                onChange={(event) => type_(event.target.value)}
                {...invalid}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !event.nativeEvent.isComposing)
                    submit();
                }}
              />
            )}
            {type !== "date" && why}
          </div>
        ) : (
          <>
            {choices}
            {typed}
            {asks.length > 0 && (choices.length > 0 || typed.length > 0) && (
              <DropdownMenuSeparator />
            )}
            {asks.map((is) => (
              <DropdownMenuItem
                key={is}
                onSelect={(event) => {
                  event.preventDefault();
                  setAsking(is);
                }}
              >
                {glyph}
                {ASKS[is]}
              </DropdownMenuItem>
            ))}
            {(choices.length > 0 || asks.length > 0 || typed.length > 0) && (
              <DropdownMenuSeparator />
            )}
            {item(
              { is: "empty", value: "" },
              type === "agent" ? "No Agent" : "Empty",
              <X aria-hidden="true" />,
            )}
          </>
        )}
      </DropdownMenuSubContent>
    </DropdownMenuSub>
  );
}
