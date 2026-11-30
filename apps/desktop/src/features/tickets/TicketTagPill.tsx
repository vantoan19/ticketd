import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Tooltip } from "@/components/ui/tooltip";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { ticketTagLabel, type TicketTagDisplay } from "./ticket-tag-display";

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
        size={iconSurface === "list" ? "ledger" : "small"}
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
          aria-label={label}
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
      {(tag.icon || (look !== "quiet" && look !== "solid")) && (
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
