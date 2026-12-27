/** The counts beside commented passages; each opens its discussion. */
import { createPortal } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { Chip } from "./marks";
import "./hosts.css";

export function PassageChips({
  root,
  chips,
  inline = false,
  onOpen,
}: {
  /** The counts follow their words, so they sit inside `root`. */
  inline?: boolean;
  root: HTMLElement | null;
  chips: Chip[];
  onOpen: (id: string) => void;
}) {
  const parent = inline ? root : root?.parentElement;
  if (!parent || !chips.length) return null;
  return createPortal(
    <div className="discussion-chips">
      {chips.map((chip) => (
        <button
          key={chip.id}
          type="button"
          className="discussion-chip"
          style={{ top: chip.top, left: chip.left }}
          aria-label={
            chip.count
              ? `Open discussion, ${chip.count} ${chip.count === 1 ? "message" : "messages"}`
              : "New discussion on this passage"
          }
          onClick={() => onOpen(chip.id)}
        >
          <DesktopIcon name="MessageSquare" size={13} />
          {chip.count || "+"}
        </button>
      ))}
    </div>,
    parent,
  );
}
