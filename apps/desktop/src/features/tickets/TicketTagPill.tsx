import { useState, type ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { TagChoiceIcon } from "./TagChoiceIcon";
import {
  ticketTagLabel,
  useTicketTagDisplay,
  type TicketTagDisplay,
} from "./ticket-tag-display";

export type TagIconSurface = "list" | "board" | "navigator";

export function TicketTagPill({
  tag,
  size = "compact",
  disclosure = "hover",
  measure = false,
  iconSurface,
  keyboard = true,
  onActivate,
  action,
}: {
  tag: TicketTagDisplay;
  size?: "compact" | "property" | "navigator" | "reader" | "library";
  disclosure?: "none" | "hover" | "focus";
  measure?: boolean;
  iconSurface?: TagIconSurface;
  keyboard?: boolean;
  onActivate?: { label: string; run: () => void };
  action?: ReactNode;
}) {
  const named = disclosure !== "none";
  const look = tag.color === "neutral" ? "quiet" : tag.look;
  const label = ticketTagLabel(tag);
  const detail = tag.description ? (
    <>
      {label}
      <br />
      {tag.description}
    </>
  ) : (
    label
  );
  if (tag.icon && iconSurface) {
    if (measure) return <span className="ticket-tag-icon-only" />;
    const glyph = (
      <TagChoiceIcon
        color={tag.color}
        icon={tag.icon}
        size={iconSurface === "navigator" ? "small" : "ledger"}
        glyphSize={iconSurface === "list" ? 15 : undefined}
      />
    );
    if (!named) {
      return <span className="ticket-tag-icon-only">{glyph}</span>;
    }
    return (
      <Tooltip content={detail} openOnPress>
        <button
          type="button"
          className="ticket-tag-icon-only"
          aria-label={tag.group === "Type" ? `Ticket type, ${tag.name}` : label}
          aria-description={tag.description ?? undefined}
          tabIndex={keyboard ? 0 : -1}
        >
          {glyph}
        </button>
      </Tooltip>
    );
  }
  const labelContents = (
    <>
      {(tag.icon ||
        size === "property" ||
        (look !== "quiet" && look !== "solid")) && (
        <TagChoiceIcon color={tag.color} icon={tag.icon} size="pill" />
      )}
      <span
        className="truncate"
        data-tag-sample={measure ? tag.name : undefined}
      >
        {measure ? null : tag.name}
      </span>
      {action}
    </>
  );
  const pill = (
    <Badge
      variant="ticket-tag"
      data-tag-color={tag.color}
      data-tag-look={look}
      data-tag-size={size}
      asChild={!!onActivate}
      {...(!onActivate && {
        role: named && tag.group && !action ? "img" : undefined,
        "aria-label": named && tag.group && !action ? label : undefined,
        tabIndex:
          disclosure === "focus" && tag.description
            ? keyboard
              ? 0
              : -1
            : undefined,
      })}
      aria-description={named ? (tag.description ?? undefined) : undefined}
    >
      {onActivate ? (
        <button
          type="button"
          tabIndex={keyboard ? 0 : -1}
          aria-label={onActivate.label}
          onClick={onActivate.run}
        >
          {labelContents}
        </button>
      ) : (
        labelContents
      )}
    </Badge>
  );
  if (!named || (!tag.group && !tag.description)) return pill;
  return <Tooltip content={detail}>{pill}</Tooltip>;
}

/** Show all tags in a two-column popover with room for large sets. */
export function TicketTagsOverflowPopover({
  tags,
  hiddenCount,
}: {
  tags: readonly string[];
  hiddenCount: number;
}) {
  const [open, setOpen] = useState(false);
  const { tagsFor: display } = useTicketTagDisplay(open);
  if (hiddenCount <= 0) return null;
  const items = display(tags);
  const label = `Show all ${tags.length} tags`;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Tooltip content={label}>
        <PopoverTrigger asChild>
          <button
            type="button"
            className="ticket-tags-overflow-btn"
            aria-label={label}
          >
            +{hiddenCount}
          </button>
        </PopoverTrigger>
      </Tooltip>
      <PopoverContent
        variant="tag-overflow"
        data-tag-columns="2"
        aria-label="All tags"
        align="start"
        sideOffset={6}
      >
        <div className="ticket-tag-overflow-header">Tags ({tags.length})</div>
        <ul>
          {items.map((tag) => (
            <li key={tag.name}>
              <TagChoiceIcon color={tag.color} icon={tag.icon} size="small" />
              <span>{tag.name}</span>
            </li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  );
}
