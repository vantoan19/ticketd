import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../artifact-reads";
import { tellApart } from "./history-words";
import "./history.css";

/** Names the shown version in the header, and opens Version history. */
export function VersionButton({
  view,
  open,
  onToggle,
  writing,
}: {
  view: ArtifactView;
  open: boolean;
  onToggle: () => void;
  /** The number of the attempt on screen instead of the version. */
  writing?: number | undefined;
}) {
  // Only a number that offline saves can share needs the history to be told apart.
  const versions = useRead(artifactVersionsRead, view.id || skip);
  const all = versions.value ?? [];
  const shown = all.find((version) => version.id === view.version_id);
  const waiting = all.filter((version) => version.contender).length;
  const apart = shown && tellApart(shown, all);
  const label =
    writing !== undefined
      ? `v${writing}`
      : view.unresolved && waiting
        ? `${waiting} handoffs`
        : `v${view.number}${apart ? ` · ${apart}` : ""}`;
  return (
    <button
      type="button"
      className="artifact-bar-button is-version"
      data-author={apart ? "" : undefined}
      aria-label={
        writing !== undefined
          ? `Version ${writing}`
          : view.unresolved
            ? label
            : `Version ${view.number}`
      }
      aria-expanded={open}
      onClick={onToggle}
    >
      <span className="truncate">{label}</span>
      <DesktopIcon name="ChevronDown" size={12} />
    </button>
  );
}
