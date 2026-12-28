import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";

/** One version to open: the number, what sets it apart, then what changed. */
export function VersionRow({
  number,
  shown,
  marks,
  lines,
  onOpen,
  shownSize = 15,
}: {
  number: number;
  shown: boolean;
  marks?: ReactNode;
  lines: ReactNode;
  onOpen: () => void;
  /** The check of a competing version is smaller. */
  shownSize?: 14 | 15;
}) {
  return (
    <button
      type="button"
      className="version-row"
      aria-pressed={shown}
      onClick={onOpen}
    >
      <span className="version-head">
        <b>v{number}</b>
        {marks}
        {shown && (
          <span className="version-shown">
            <DesktopIcon name="Check" size={shownSize} />
          </span>
        )}
      </span>
      {lines}
    </button>
  );
}
