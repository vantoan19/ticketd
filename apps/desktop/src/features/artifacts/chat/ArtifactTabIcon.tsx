import { useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useRead } from "@/lib/workspace-reads";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import { artifactRead } from "../artifact-reads";
import { typeIcons } from "../artifact-words";

export function DesignTabIcon() {
  return (
    <span className="design-tab-icon">
      <DesktopIcon name={typeIcons.design} />
    </span>
  );
}

function TypeIcon({ id }: { id: string }) {
  const view = useRead(artifactRead, { id, version: null });
  const type = view.value?.artifact_type;
  if (type === "design") return <DesignTabIcon />;
  return <DesktopIcon name={type ? typeIcons[type] : "Box"} size={15} />;
}

/** The mark of an Artifact's tab: its type. */
export function ArtifactTabIcon({ id }: { id: string }) {
  return useContext(ReadsContext) ? (
    <TypeIcon id={id} />
  ) : (
    <DesktopIcon name="Box" size={15} />
  );
}
