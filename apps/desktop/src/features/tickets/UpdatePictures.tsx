import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import "@/components/ui/disclosure.css";

/** Two rows of four stay open; the rest wait behind one row. */
const OPEN_PICTURES = 8;

/**
 * Three pictures or more in one update stand in a grid with their names
 * (activity.css). The text above it clamps on its own.
 */
export function UpdatePictures({
  count,
  children,
}: {
  count: number;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const more = count - OPEN_PICTURES;
  return (
    <div
      className="markdown-preview activity-note"
      data-pictures={open || more <= 0 ? "all" : "first"}
    >
      {children}
      {more > 0 && (
        <button
          type="button"
          className="ui-disclosure-trigger"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          <DesktopIcon name="ChevronRight" />
          <span>
            {open
              ? "Show fewer pictures"
              : `Show ${more} more ${more === 1 ? "picture" : "pictures"}`}
          </span>
        </button>
      )}
    </div>
  );
}
