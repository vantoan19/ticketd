/**
 * The one deliberate step that lets an Agent save a version from a discussion: it names
 * the Artifact, the version to start from and the Agent. One click, one result.
 */
import { useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import type { Write } from "@/features/discussions/Thread";
import { agentRequests } from "@/lib/api/agent-requests";
import type { ArtifactView } from "@/lib/api/artifacts";
import "../artifact-dialog.css";

const QUESTION =
  "Make the change you suggested and keep my comment on this version.";

export function RevisionDialog({
  view,
  discussionId,
  agent,
  suggestion,
  write,
  onClose,
}: {
  view: ArtifactView;
  discussionId: string;
  agent: { id: string; name: string };
  /** The reply the request is made from. */
  suggestion: string;
  write: Write;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const ask = async () => {
    setBusy(true);
    // A failure shows in the panel, and the same choice retries the same request.
    await write(
      JSON.stringify(["revise", discussionId, agent.id, view.version_id]),
      "ask for the revision",
      (requestId) =>
        agentRequests.send(
          { discussionId, documentId: null, selection: null },
          {
            requestId,
            agentId: agent.id,
            question: QUESTION,
            excluded: [],
            change: {
              kind: "artifact",
              id: view.id,
              version_id: view.version_id,
            },
          },
        ),
    );
    onClose();
  };
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && !busy && onClose()}
      variant="centered"
      size="sm"
      title="Request revision"
      primaryLabel={`Create v${view.next_number}`}
      blockedReason={null}
      busy={busy}
      onSubmit={() => void ask()}
    >
      <div className="artifact-revise artifact-modal">
        <p>
          Ask {agent.name} to make this change in{" "}
          <b>
            {view.title} · v{view.number}
          </b>
          . The discussion stays on this version.
        </p>
        <p>{suggestion}</p>
      </div>
    </DialogShell>
  );
}
