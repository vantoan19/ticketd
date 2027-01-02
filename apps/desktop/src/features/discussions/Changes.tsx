/**
 * Changes asked for from a discussion: what the target shows now, and the person's
 * record of it. Nothing here reads a reply to decide whether the work was done.
 */
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { changes, type ChangeRequest } from "@/lib/api/discussion-changes";
import type { DiscussionOutcome } from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

const FILES_SHOWN = 8;

const count = (items: unknown[], one: string) =>
  `${items.length} ${one}${items.length === 1 ? "" : "s"}`;

const folderName = (path: string) =>
  path.split(/[\\/]/).filter(Boolean).pop() ?? path;

/** What the closed row offers: a changed target is there to be read. */
const rowName = ({ check }: ChangeRequest) =>
  check.state === "document_changed"
    ? "Review edit"
    : check.state === "folder_changed"
      ? "Review code change"
      : "Requested change";

const ended = (state: ChangeRequest["request"]["state"]) =>
  state === "answered" || state === "unanswered" || state === "stopped";

function summary({ request, target, check }: ChangeRequest, readOnly: boolean) {
  const place = target.kind === "document" ? "The Document" : "The folder";
  switch (check.state) {
    case "unchanged":
      return ended(request.state)
        ? `${place} reads as it did before. Open the Chat to see why, then ask again.`
        : `${request.agent_name} has not changed anything yet.`;
    case "document_changed":
      // No earlier text is kept, so there is nothing to mark: the person reads it.
      return !ended(request.state)
        ? `The Document has changed. ${request.agent_name} is still working.`
        : readOnly
          ? "The Document changed since you asked."
          : "Read the changed Document, then record the result.";
    case "folder_changed":
      return `${[
        check.commits.length && count(check.commits, "commit"),
        check.uncommitted.length &&
          count(check.uncommitted, "uncommitted file"),
      ]
        .filter(Boolean)
        .join(
          ", ",
        )} in ${folderName(target.kind === "folder" ? target.path : "")}`;
    // An Artifact's requests show in the thread, by the Artifact's own parts.
    case "artifact_saved":
    case "artifact_unchanged":
    case "artifact_stale":
    case "artifact_waiting":
      return null;
    case "unverifiable":
      return `ticketd cannot confirm this: ${check.reason}. Review it yourself; nothing is recorded.`;
  }
}

export function Changes({
  discussionId,
  outcomes,
  reloadKey,
  readOnly,
  onRecorded,
  onShown,
}: {
  discussionId: string;
  outcomes: DiscussionOutcome[];
  reloadKey: string;
  readOnly: boolean;
  onRecorded: () => void;
  /** Whether a change has a row or a card here. */
  onShown: (shown: boolean) => void;
}) {
  const [items, setItems] = useState<ChangeRequest[]>([]);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [version, setVersion] = useState(0);
  // The change whose row is open.
  const [reading, setReading] = useState<string | null>(null);

  useEffect(() => {
    let stale = false;
    changes.list(discussionId).then(
      (found) => {
        if (!stale) setItems(found);
      },
      (reason: unknown) => {
        if (!stale)
          setFailure(describeFailure(reason, "check the requested change"));
      },
    );
    return () => {
      stale = true;
    };
  }, [discussionId, reloadKey, version]);

  const record = async (id: string, revision: string, partial: boolean) => {
    setBusy(true);
    setFailure(null);
    try {
      await changes.record(id, revision, partial);
      onRecorded();
    } catch (reason) {
      setFailure(
        describeFailure(reason, "record the result", { readable: true }),
      );
    }
    // What the person was shown may be out of date either way.
    setVersion((value) => value + 1);
    setBusy(false);
  };

  // A recorded result is shown with the discussion's other outcomes.
  const open = items.filter(
    ({ request, target, check }) =>
      target.kind !== "artifact" &&
      !outcomes.some(
        (outcome) =>
          "revision" in check &&
          outcome.id === `${request.id}:${check.revision}`,
      ),
  );
  const shown = open.length > 0;
  useEffect(() => onShown(shown), [shown, onShown]);
  if (!shown && !failure) return null;

  return (
    <>
      {failure && <FailureAlert size="compact" failure={failure} />}
      {open.map((change) => {
        const { request, check } = change;
        const files =
          check.state === "folder_changed"
            ? [...new Set([...check.committed, ...check.uncommitted])]
            : [];
        if (reading !== request.id)
          return (
            <button
              type="button"
              key={request.id}
              className="discussion-result discussion-change-row"
              aria-expanded={false}
              onClick={() => setReading(request.id)}
            >
              <DesktopIcon name="FilePenLine" size={14} />
              <span>{rowName(change)}</span>
              <DesktopIcon name="ChevronRight" size={14} />
            </button>
          );
        return (
          <section
            key={request.id}
            className="discussion-result discussion-change-panel"
            aria-label="Requested change"
          >
            <h3>
              <DesktopIcon name="FilePenLine" />
              Requested change
            </h3>
            <p>{summary(change, readOnly)}</p>
            {files.length > 0 && (
              <ul>
                {files.slice(0, FILES_SHOWN).map((file) => (
                  <li key={file}>{file}</li>
                ))}
                {files.length > FILES_SHOWN && (
                  <li>{files.length - FILES_SHOWN} more</li>
                )}
              </ul>
            )}
            <div className="discussion-change-actions">
              {!readOnly && "revision" in check && (
                <>
                  <Button
                    type="button"
                    size="control"
                    disabled={busy}
                    onClick={() =>
                      void record(request.id, check.revision, false)
                    }
                  >
                    <DesktopIcon name="Check" />
                    Record as done
                  </Button>
                  <Button
                    type="button"
                    variant="ghost-foreground"
                    size="control"
                    disabled={busy}
                    onClick={() =>
                      void record(request.id, check.revision, true)
                    }
                  >
                    Record as partly done
                  </Button>
                </>
              )}
              <Button
                type="button"
                variant="ghost-foreground"
                size="control"
                onClick={() => setReading(null)}
              >
                Cancel
              </Button>
            </div>
          </section>
        );
      })}
    </>
  );
}
