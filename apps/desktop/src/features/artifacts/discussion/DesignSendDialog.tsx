/**
 * The one deliberate step that sends chosen comments of a Design to an Agent: it names
 * the comments, the version to start from and who answers. One click, one request.
 */
import { useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { readReferences } from "@/features/discussions/references";
import type { Write } from "@/features/discussions/Thread";
import { useAgents } from "@/features/discussions/use-agents";
import type { ArtifactView } from "@/lib/api/artifacts";
import { designRequests, type DesignRequests } from "@/lib/api/design-requests";
import type { Discussion } from "@/lib/api/discussions";
import "../artifact-dialog.css";
import "./revision.css";

const CHAT = "chat:";
const AGENT = "agent:";

export function DesignSendDialog({
  view,
  comments,
  maker,
  write,
  onSent,
  onClose,
}: {
  view: ArtifactView;
  comments: Discussion[];
  /** The Chat that made the current version, while it is on this computer. */
  maker: DesignRequests["maker"];
  write: Write;
  onSent: () => void;
  onClose: () => void;
}) {
  const agents = useAgents();
  const [picked, setPicked] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const recipients = [
    ...(maker
      ? [
          {
            value: CHAT + maker.chat_id,
            label: `The Chat that made it${maker.title ? `: ${maker.title}` : ""}`,
          },
        ]
      : []),
    ...(agents ?? []).map((agent) => ({
      value: AGENT + agent.id,
      label: agent.name,
    })),
  ];
  const chosen = picked ?? recipients[0]?.value ?? null;
  const send = async () => {
    if (!chosen) return;
    setBusy(true);
    const ids = comments.map((comment) => comment.id);
    // A failure shows in the panel, and the same choice retries the same request.
    const sent = await write(
      JSON.stringify(["send", view.id, view.version_id, ids, chosen]),
      "send the comments",
      (requestId) =>
        designRequests.send({
          request_id: requestId,
          artifact_id: view.id,
          version_id: view.version_id,
          discussion_ids: ids,
          chat_id: chosen.startsWith(CHAT) ? chosen.slice(CHAT.length) : null,
          agent_id: chosen.startsWith(AGENT)
            ? chosen.slice(AGENT.length)
            : null,
        }),
    );
    if (sent) onSent();
    onClose();
  };
  const count = comments.length;
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && !busy && onClose()}
      variant="centered"
      size="sm"
      title="Request revision"
      primaryLabel={count === 1 ? "Send 1 comment" : `Send ${count} comments`}
      blockedReason={
        chosen
          ? null
          : agents === undefined
            ? "Reading the saved Agents…"
            : "No Agent is saved yet. Add one in Settings."
      }
      busy={busy}
      onSubmit={() => void send()}
    >
      <div className="artifact-revise artifact-modal">
        <p>
          Ask for these changes to{" "}
          <b>
            {view.title} · v{view.number}
          </b>
          . Each comment gets its own reply.
        </p>
        <ol className="artifact-send-list">
          {comments.map((comment) => (
            <li key={comment.id}>
              {comment.first_entry &&
                readReferences(comment.first_entry.body).words}
            </li>
          ))}
        </ol>
        {chosen && (
          <label className="artifact-send-to">
            <span>Who answers</span>
            <Select value={chosen} onValueChange={setPicked}>
              <SelectTrigger size="sm" aria-label="Who answers">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {recipients.map((each) => (
                  <SelectItem key={each.value} value={each.value}>
                    {each.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
        )}
      </div>
    </DialogShell>
  );
}
