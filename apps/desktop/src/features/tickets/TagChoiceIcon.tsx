import {
  Bug,
  FlaskConical,
  PenTool,
  Sparkles,
  Tag,
  Wrench,
} from "lucide-react";
import type {
  TicketTagColor,
  TicketTagGlyph,
  TicketTagIcon,
} from "@/lib/api/ticket-tag-groups";
import "./ticket-tag-appearance.css";

const glyphs = {
  bug: Bug,
  pen_tool: PenTool,
  sparkles: Sparkles,
  flask_conical: FlaskConical,
  wrench: Wrench,
} satisfies Record<TicketTagGlyph, typeof Tag>;

/** The shared tag marker. Space for a glyph is aligned with ordinary dots. */
export function TagChoiceIcon({
  empty = false,
  color = "neutral",
  icon,
  size = "choice",
}: {
  empty?: boolean;
  color?: TicketTagColor;
  icon?: TicketTagIcon | null;
  size?: "choice" | "picker" | "pill" | "swatch" | "tile" | "ledger" | "small";
}) {
  if (empty) {
    return (
      <span aria-hidden className="ticket-tag-marker">
        <span className="ticket-picker-empty-mark" />
      </span>
    );
  }
  const Glyph = icon?.kind === "builtin" ? glyphs[icon.glyph] : Tag;
  return (
    <span
      aria-hidden
      className="ticket-tag-marker"
      data-tag-color={color}
      data-marker-size={size}
      data-artwork={!!icon || undefined}
    >
      {icon?.kind === "image" ? (
        <img
          alt=""
          src={`data:image/png;base64,${icon.png}`}
          draggable={false}
        />
      ) : icon || size === "tile" ? (
        <Glyph />
      ) : (
        <span className="ticket-tag-dot" />
      )}
    </span>
  );
}
