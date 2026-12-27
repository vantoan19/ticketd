/** What a discussion became: its links, and making a ticket from its conclusion. */
import { Tooltip } from "@/components/ui/tooltip";
import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { discussions, type DiscussionOutcome } from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { loadPreferences } from "@/lib/preferences";
import type { About } from "./MessageContext";
export function Outcomes({
  outcomes,
  onOpenTicket,
}: {
  outcomes: DiscussionOutcome[];
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  // An Artifact's new version shows under the reply that made it.
  const shown = outcomes.filter(({ kind }) => kind !== "artifact");
  return shown.map(({ id, kind, partial, target }) =>
    kind !== "ticket" ? (
      <p key={id} className="discussion-result discussion-done">
        <DesktopIcon name="CircleCheck" />
        {kind === "document" ? "Document updated" : "Implemented in "}
        {kind === "implementation" && target?.reference}
        {partial ? " (partly)" : ""}
      </p>
    ) : target ? (
      <button
        key={id}
        type="button"
        className="discussion-result discussion-row"
        aria-label={`${target.reference} · ${target.title}${target.trashed ? " (in Trash)" : ""}`}
        disabled={!onOpenTicket}
        onClick={() => onOpenTicket?.(target.reference)}
      >
        <DesktopIcon name="CircleDashed" />
        <span className="discussion-row-words">
          <Tooltip content={target.title} overflowOnly>
            <strong>{target.title}</strong>
          </Tooltip>
          <small>
            {target.reference}
            {target.trashed ? " · In Trash" : ""}
          </small>
        </span>
        <DesktopIcon name="ChevronRight" size={14} />
      </button>
    ) : (
      <p key={id} className="discussion-result discussion-done">
        Linked ticket is not in this Workspace
      </p>
    ),
  );
}

/**
 * Every attempt carries the same ID. A lost reply is checked against what was saved
 * before another attempt is offered.
 */
export function CreateTicketForm({
  discussionId,
  conclusion,
  about,
  onSaved,
  onCancel,
}: {
  discussionId: string;
  conclusion: string;
  /** What the discussion is on, which the ticket stays linked to. */
  about?: About | undefined;
  onSaved: () => void;
  onCancel: () => void;
}) {
  const [actionId] = useState(() => crypto.randomUUID());
  const [title, setTitle] = useState("");
  const [body, setBody] = useState(conclusion);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [unknown, setUnknown] = useState(false);

  /** Whether the action was saved; null when that cannot be read. */
  const saved = () =>
    discussions.outcome(actionId).then(
      (outcome) => outcome !== null,
      () => null,
    );

  const create = async () => {
    setBusy(true);
    setFailure(null);
    try {
      await discussions.createTicket(discussionId, actionId, {
        title: title.trim(),
        body,
        follow: loadPreferences().followCreated,
      });
      onSaved();
      return;
    } catch (reason) {
      const found = await saved();
      if (found) {
        onSaved();
        return;
      }
      setUnknown(found === null);
      setFailure(
        describeFailure(reason, "create the ticket", { readable: true }),
      );
    }
    setBusy(false);
  };

  const check = async () => {
    const found = await saved();
    if (found) onSaved();
    else if (found === false) {
      setUnknown(false);
      setFailure(null);
      setBusy(false);
    }
  };

  return (
    <DialogShell
      open
      onOpenChange={(next) => {
        if (!next) onCancel();
      }}
      title="New ticket"
      variant="centered"
      primaryLabel={unknown ? "Check again" : "Create ticket"}
      blockedReason={title.trim() ? null : "Add a title to create."}
      busy={busy && !unknown}
      onSubmit={() => void (unknown ? check() : create())}
      error={
        unknown ? (
          <p role="status">
            The ticket may or may not have been created. Check before trying
            again.
          </p>
        ) : (
          failure && <FailureAlert size="compact" failure={failure} />
        )
      }
    >
      <label className="discussion-ticket-field">
        Title
        <Input
          aria-label="Ticket title"
          value={title}
          onChange={(event) => setTitle(event.target.value)}
        />
      </label>
      <label className="discussion-ticket-field">
        Description
        <Textarea
          aria-label="Ticket description"
          rows={4}
          value={body}
          onChange={(event) => setBody(event.target.value)}
        />
      </label>
      {about && (
        <div className="discussion-ticket-link">
          <span className="discussion-muted">
            Linked discussion · {about.title}
          </span>
          {about.text && <span>{about.text}</span>}
        </div>
      )}
    </DialogShell>
  );
}
