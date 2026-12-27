import { useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { ArtifactNavigation } from "@/features/documents/navigation";
import type { ArtifactOwnerInput } from "@/lib/api/artifact-organize";
import { skip, useRead } from "@/lib/workspace-reads";
import { typeIcons } from "../artifact-words";
import { linkedArtifactsRead } from "./organize-reads";
import "./organize.css";

/** The Artifacts a ticket, Plan or Document links to. It says nothing when there are none. */
export function LinkedArtifacts({ owner }: { owner: ArtifactOwnerInput }) {
  const open = useContext(ArtifactNavigation);
  const linked = useRead(linkedArtifactsRead, open ? owner : skip);
  if (!open) return null;
  // Only a failure that trying again can fix takes room on the record.
  if (!linked.value)
    return linked.failure?.action === "retry" ? (
      <FailureState
        size="inline"
        failure={linked.failure}
        onRetry={() => void linked.retry()}
      />
    ) : null;
  if (linked.value.length === 0) return null;
  return (
    <section className="artifact-linked" aria-label="Artifacts">
      <h2>Artifacts</h2>
      <ul>
        {linked.value.map((artifact) => (
          <li key={artifact.id}>
            <button type="button" onClick={() => open(artifact.uri)}>
              <DesktopIcon
                name={
                  artifact.artifact_type
                    ? typeIcons[artifact.artifact_type]
                    : "File"
                }
              />
              <span className="artifact-linked-name">
                {artifact.title ?? "Missing Artifact"}
              </span>
              {artifact.pinned !== null && (
                <span className="artifact-linked-pin">v{artifact.pinned}</span>
              )}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
