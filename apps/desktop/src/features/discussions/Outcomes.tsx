/** What a discussion became: its links, and making a ticket from its conclusion. */
import { Tooltip } from "@/components/ui/tooltip";
import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { discussions, type DiscussionOutcome } from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { loadPreferences } from "@/lib/preferences";

export function Outcomes({
  outcomes,
  onOpenTicket,
}: {
  outcomes: DiscussionOutcome[];
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  // An Artifact's new version shows under the reply that made it.
  const shown = outcomes.filter(({ kind }) => kind !== "artifact");
  if (!shown.length) return null;
  return (
    <ul className="document-discussion-outcomes">
      {shown.map(({ id, kind, partial, target }) => (
        <li key={id}>
          {kind !== "ticket" ? (
            <span className="discussion-done">
              <DesktopIcon name="CircleCheck" />
              {kind === "document" ? "Document updated" : "Implemented in "}
              {kind === "implementation" && target?.reference}
              {partial ? " (partly)" : ""}
            </span>
          ) : target ? (
            <button
              type="button"
              className="discussion-row"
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
            <span>Linked ticket is not in this Workspace</span>
          )}
        </li>
      ))}
    </ul>
  );
}

/**
 * One form is one action: every attempt carries the same ID. A lost reply is checked
 * against what was saved before another attempt is offered.
 */
export function CreateTicketForm({
  discussionId,
  conclusion,
  onSaved,
  onCancel,
}: {
  discussionId: string;
  conclusion: string;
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

  const create = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !title.trim()) return;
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
    <form className="document-discussions-composer" onSubmit={create}>
      <Input
        aria-label="Ticket title"
        placeholder="Ticket title"
        value={title}
        autoFocus
        onChange={(event) => setTitle(event.target.value)}
      />
      <Textarea
        aria-label="Ticket description"
        className="min-h-16"
        value={body}
        onChange={(event) => setBody(event.target.value)}
      />
      {unknown ? (
        <>
          <p role="status">
            The ticket may or may not have been created. Check before trying
            again.
          </p>
          <Button type="button" size="control" onClick={check}>
            Check again
          </Button>
        </>
      ) : (
        <>
          {failure && <FailureAlert size="compact" failure={failure} />}
          <Button type="submit" size="control" disabled={busy || !title.trim()}>
            Create
          </Button>
        </>
      )}
      <Button type="button" variant="ghost" size="control" onClick={onCancel}>
        Cancel
      </Button>
    </form>
  );
}
