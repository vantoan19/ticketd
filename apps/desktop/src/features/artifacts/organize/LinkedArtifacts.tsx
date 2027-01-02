import { useContext } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { ArtifactNavigation } from "@/features/documents/navigation";
import type { ArtifactOwnerInput } from "@/lib/api/artifact-organize";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../artifact-reads";
import { typeIcons } from "../artifact-words";
import { artifactLinkRead } from "../chat/chat-artifact-reads";
import { DesignCard } from "../design-picture/DesignCard";
import type { ArtifactLinked } from "@/lib/api/artifact-organize";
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
            {artifact.artifact_type === "design" ? (
              <LinkedDesign artifact={artifact} open={open} />
            ) : (
              <LinkedRow artifact={artifact} open={open} />
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

type Row = { artifact: ArtifactLinked; open: (uri: string) => void };

function LinkedRow({ artifact, open }: Row) {
  return (
    <button type="button" onClick={() => open(artifact.uri)}>
      <DesktopIcon
        name={
          artifact.artifact_type ? typeIcons[artifact.artifact_type] : "File"
        }
      />
      <span className="artifact-linked-name">
        {artifact.title ?? "Missing Artifact"}
      </span>
      {artifact.pinned !== null && (
        <span className="artifact-linked-pin">v{artifact.pinned}</span>
      )}
    </button>
  );
}

/** A linked Design shows the version the link means: the pinned one, or current. */
function LinkedDesign({ artifact, open }: Row) {
  const target = useRead(artifactLinkRead, artifact.uri).value;
  const versions = useRead(artifactVersionsRead, artifact.id).value;
  const versionId =
    target?.resolution.pinned_version_id ?? target?.current_version_id;
  const number = versions?.find((version) => version.id === versionId)?.number;
  if (!versionId || !number || !artifact.title)
    return <LinkedRow artifact={artifact} open={open} />;
  return (
    <DesignCard
      artifactId={artifact.id}
      versionId={versionId}
      title={artifact.title}
      facts={[`v${number}`]}
      label={`Open ${artifact.title}, v${number}`}
      onOpen={() => open(artifact.uri)}
    />
  );
}
