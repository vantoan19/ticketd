import { DesktopIcon } from "@/components/ui/desktop-icon";
import { tagGlyphIcon } from "@/features/settings/tags/tag-glyph-icon";
import type {
  TicketTagColor,
  TicketTagIcon,
} from "@/lib/api/ticket-tag-groups";
import "./ticket-tag-appearance.css";

/** The shared tag marker. Space for a glyph is aligned with ordinary dots. */
export function TagChoiceIcon({
  empty = false,
  color = "neutral",
  icon,
  size = "choice",
  glyphSize,
}: {
  empty?: boolean;
  color?: TicketTagColor;
  icon?: TicketTagIcon | null;
  size?: "choice" | "picker" | "pill" | "swatch" | "tile" | "ledger" | "small";
  /** A surface's own glyph size, when it differs from the marker's. */
  glyphSize?: 15 | 20 | undefined;
}) {
  if (empty) {
    return (
      <span aria-hidden className="ticket-tag-marker">
        <span className="ticket-picker-empty-mark" />
      </span>
    );
  }
  const glyph = icon?.kind === "builtin" ? tagGlyphIcon(icon.glyph) : null;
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
        <DesktopIcon
          name={glyph ?? "Tag"}
          size={glyphSize ?? (size === "pill" || size === "small" ? 14 : 16)}
        />
      ) : (
        <span className="ticket-tag-dot" />
      )}
    </span>
  );
}
