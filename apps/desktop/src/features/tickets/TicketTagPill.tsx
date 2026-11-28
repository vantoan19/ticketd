import { Badge } from "@/components/ui/badge";
import { Tooltip } from "@/components/ui/tooltip";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { ticketTagLabel, type TicketTagDisplay } from "./ticket-tag-display";

export function TicketTagPill({
  tag,
  size = "compact",
  disclosure = "hover",
  measure = false,
  keyboard = true,
}: {
  tag: TicketTagDisplay;
  size?: "compact" | "property" | "navigator";
  disclosure?: "none" | "hover" | "focus";
  measure?: boolean;
  keyboard?: boolean;
}) {
  const named = disclosure !== "none";
  const look = tag.color === "neutral" ? "quiet" : tag.look;
  const pill = (
    <Badge
      variant="ticket-tag"
      data-tag-color={tag.color}
      data-tag-look={look}
      data-tag-size={size}
      role={named && tag.group ? "img" : undefined}
      aria-label={named && tag.group ? ticketTagLabel(tag) : undefined}
      aria-description={named ? (tag.description ?? undefined) : undefined}
      tabIndex={
        disclosure === "focus" && tag.description
          ? keyboard
            ? 0
            : -1
          : undefined
      }
    >
      {look !== "quiet" && look !== "solid" && (
        <TagChoiceIcon color={tag.color} size="pill" />
      )}
      <span
        className="truncate"
        data-tag-sample={measure ? tag.name : undefined}
      >
        {measure ? null : tag.name}
      </span>
    </Badge>
  );
  if (!named || (!tag.group && !tag.description)) return pill;
  return (
    <Tooltip
      content={
        tag.description ? (
          <>
            {ticketTagLabel(tag)}
            <br />
            {tag.description}
          </>
        ) : (
          ticketTagLabel(tag)
        )
      }
    >
      {pill}
    </Tooltip>
  );
}
