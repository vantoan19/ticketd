import { Minus, Tag } from "lucide-react";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import "./ticket-tag-appearance.css";

/** The shared tag marker. Space for a glyph is aligned with ordinary dots. */
export function TagChoiceIcon({
  empty = false,
  color = "neutral",
  size = "choice",
}: {
  empty?: boolean;
  color?: TicketTagColor;
  size?: "choice" | "pill" | "swatch" | "tile";
}) {
  if (empty) return <Minus aria-hidden className="text-muted-foreground" />;
  return (
    <span
      aria-hidden
      className="ticket-tag-marker"
      data-tag-color={color}
      data-marker-size={size}
    >
      {size === "tile" ? <Tag /> : <span className="ticket-tag-dot" />}
    </span>
  );
}
