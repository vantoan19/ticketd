import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useRead } from "@/lib/workspace-reads";
import { typeIcons } from "../artifact-words";
import { DesignPicture } from "./DesignPicture";
import { designScreensRead } from "./design-picture-reads";
import "./design-picture.css";

/**
 * One version of a Design as a card: its picture, its name and how many screens it
 * holds. `facts` come before the screens, such as `v3`.
 */
export function DesignCard({
  artifactId,
  versionId,
  title,
  facts,
  label,
  onOpen,
}: {
  artifactId: string;
  versionId: string;
  title: ReactNode;
  facts: (string | false | null | undefined)[];
  /** The card's name for a screen reader, before the number of screens. */
  label: string;
  onOpen: () => void;
}) {
  const status = useRead(designScreensRead, {
    id: artifactId,
    version: versionId,
  }).value;
  const count = status?.status === "ready" ? status.design.screens.length : 0;
  const screens = count && `${count} ${count === 1 ? "screen" : "screens"}`;
  const shown = [...facts, screens].filter(Boolean);
  return (
    <button
      type="button"
      className="design-card"
      aria-label={[label, screens].filter(Boolean).join(", ")}
      onClick={onOpen}
    >
      <span className="design-card-thumb">
        <DesignPicture
          artifactId={artifactId}
          versionId={versionId}
          fallback={<DesktopIcon name={typeIcons.design} size={20} />}
        />
      </span>
      <span className="design-card-text">
        <strong className="truncate">{title}</strong>
        <small className="truncate">{shown.join(" · ")}</small>
      </span>
      <DesktopIcon name="ArrowUpRight" size={15} />
    </button>
  );
}
