import { useEffect, useMemo, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FieldLegend, FieldSet } from "@/components/ui/field";
import { useStatusLine } from "@/components/ui/use-status-line";
import { isWorkspaceCode, toFailure } from "@/lib/api/bridge-failure";
import { describeFailure, sentence } from "@/lib/api/describe-failure";
import {
  tagCollectionLabels,
  tagCollections,
  type TagCollection,
  type TicketTagGroup,
} from "@/lib/api/ticket-tag-groups";
import {
  ticketTagMovesClient,
  type TicketTagMove,
  type TicketTagMoveChoice,
  type TicketTagMovePreview,
} from "@/lib/api/ticket-tag-moves";
import { TicketTagMoveChoices } from "./TicketTagMoveChoices";

type PreviewResult =
  | { change: TicketTagMove; preview: TicketTagMovePreview }
  | { change: TicketTagMove; error: string; missingGroup: boolean };

function failureMessage(reason: unknown, action: string) {
  const failure = describeFailure(reason, action, { readable: true });
  return `${failure.title}. ${failure.sentence}`;
}

export function TagScopeDialog({
  group,
  blocked,
  opener,
  onClose,
  onSaved,
  onRefresh,
}: {
  group: TicketTagGroup;
  blocked: string | null;
  opener: React.RefObject<HTMLElement | null>;
  onClose: () => void;
  onSaved: () => void;
  onRefresh: () => void;
}) {
  const [scope, setScope] = useState(group.scope);
  const [read, setRead] = useState<PreviewResult | null>(null);
  const [readAttempt, setReadAttempt] = useState(0);
  const [selection, setSelection] = useState<{
    basis: string;
    values: Record<string, string>;
  } | null>(null);
  const [attempt, setAttempt] = useState<{
    id: string;
    change: TicketTagMove;
    basis: string;
    choices: TicketTagMoveChoice[];
    unconfirmed: boolean;
  } | null>(null);
  const [pending, setPending] = useState(false);
  const [stale, setStale] = useState(false);
  const [error, setError] = useState("");
  const status = useStatusLine();
  const changed =
    group.scope.length !== scope.length ||
    group.scope.some((collection) => !scope.includes(collection));
  const change = useMemo<TicketTagMove | null>(
    () =>
      changed
        ? { destination: { kind: "scope", id: group.id, scope }, tags: [] }
        : null,
    [changed, group.id, scope],
  );
  const current = read?.change === change ? read : null;
  const preview = current && "preview" in current ? current.preview : null;
  const previewFailure = current && "error" in current ? current : null;
  const previewError = previewFailure?.error ?? "";
  const original = preview?.scope_before ?? group.scope;
  const added = scope.filter((collection) => !original.includes(collection));
  const removed = original.filter((collection) => !scope.includes(collection));
  const conflicts = preview?.conflicts ?? [];
  const matchingAttempt = attempt?.basis === preview?.basis ? attempt : null;
  const choices = matchingAttempt
    ? Object.fromEntries(
        matchingAttempt.choices.map(({ reference, tag_id }) => [
          reference,
          tag_id,
        ]),
      )
    : selection && selection.basis === preview?.basis
      ? selection.values
      : {};
  // Replay the original request after a lost reply, even if a new preview
  // sees the committed scope. A refused request can follow the new preview.
  const savedAttempt = attempt?.unconfirmed ? attempt : matchingAttempt;
  const groupUnavailable = !!(previewFailure?.missingGroup && !savedAttempt);
  const previewChanged = !!(preview && attempt && !savedAttempt);
  const choicesMade = conflicts.filter(
    ({ reference }) => !!choices[reference],
  ).length;
  const affected = preview
    ? preview.affected_tickets +
      preview.affected_documents +
      preview.affected_files
    : 0;

  useEffect(() => {
    if (!change || blocked) return;
    let active = true;
    void ticketTagMovesClient.preview(change).then(
      (preview) => {
        if (active) setRead({ change, preview });
      },
      (reason: unknown) => {
        if (active)
          setRead({
            change,
            error: failureMessage(reason, "preview the scope"),
            missingGroup: toFailure(reason).code === "not_found",
          });
      },
    );
    return () => {
      active = false;
    };
  }, [change, blocked, readAttempt]);

  function toggle(collection: TagCollection) {
    setScope((current) =>
      tagCollections.filter((candidate) =>
        candidate === collection
          ? !current.includes(candidate)
          : current.includes(candidate),
      ),
    );
    setRead(null);
    setSelection(null);
    setAttempt(null);
    setStale(false);
    setError("");
  }

  function refresh() {
    setRead(null);
    setReadAttempt((attempt) => attempt + 1);
  }

  async function apply() {
    if (blocked || pending || groupUnavailable) return;
    if (!savedAttempt && previewError) {
      refresh();
      return;
    }
    const submission =
      savedAttempt ??
      (change && preview && choicesMade === conflicts.length
        ? {
            id: crypto.randomUUID(),
            change,
            basis: preview.basis,
            choices: conflicts.flatMap(({ reference }) => {
              const tag_id = choices[reference];
              return tag_id ? [{ reference, tag_id }] : [];
            }),
            unconfirmed: false,
          }
        : null);
    if (!submission) return;
    setAttempt(submission);
    setPending(true);
    setError("");
    try {
      const result = await ticketTagMovesClient.apply(
        submission.change,
        submission.basis,
        submission.choices,
        submission.id,
      );
      const undoId = crypto.randomUUID();
      status.show({
        message: `Updated scope for ${result.destination_name}`,
        undo: async () => {
          try {
            await ticketTagMovesClient.undo(submission.id, undoId);
            onRefresh();
            status.show({
              message: `Restored scope for ${result.destination_name}`,
            });
          } catch (reason) {
            const failure = toFailure(reason);
            if (failure.kind !== "conflict") throw reason;
            status.show({
              message: `Couldn't restore scope. ${sentence(failure.message)}`,
              tone: "error",
            });
          }
        },
      });
      onSaved();
    } catch (reason) {
      const failure = toFailure(reason);
      if (failure.code === "review_changed") {
        setAttempt(null);
        setStale(true);
        setSelection(null);
        refresh();
      } else if (failure.code === "not_found") {
        setAttempt(null);
        setSelection(null);
        setRead({
          change: submission.change,
          error: failureMessage(reason, "apply the scope"),
          missingGroup: true,
        });
        setReadAttempt((attempt) => attempt + 1);
      } else {
        if (!isWorkspaceCode(failure.kind)) {
          setAttempt({ ...submission, unconfirmed: true });
        }
        setError(failureMessage(reason, "apply the scope"));
      }
    } finally {
      setPending(false);
    }
  }

  const choiceProgress = `${choicesMade} of ${conflicts.length} choices made`;
  const blockedReason =
    blocked ??
    (groupUnavailable
      ? "Choose an existing group in Workspace Tags."
      : savedAttempt?.unconfirmed
        ? null
        : !change
          ? "Choose which collections to change."
          : !preview && !previewError
            ? "Reviewing tag assignments…"
            : preview && !added.length && !removed.length
              ? "The scope is up to date."
              : choicesMade !== conflicts.length
                ? choiceProgress
                : null);
  return (
    <DialogShell
      open
      title={`Edit scope for ${group.name}`}
      description="An item can have one value from this group in each selected collection."
      busy={pending}
      primaryLabel={
        savedAttempt && error
          ? "Retry apply"
          : previewError && !groupUnavailable
            ? "Retry preview"
            : "Apply scope"
      }
      {...(groupUnavailable && { cancelLabel: "Close" })}
      blockedReason={blockedReason}
      footerNote={conflicts.length ? choiceProgress : undefined}
      error={(previewChanged ? "" : error) || previewError}
      onOpenChange={(open) => {
        if (open) return;
        onClose();
        if (previewFailure?.missingGroup) onRefresh();
      }}
      onSubmit={() => void apply()}
      returnFocus={opener}
    >
      <div className="tag-scope-fields flex flex-col gap-4">
        <FieldSet
          disabled={pending || !!blocked || !!savedAttempt || groupUnavailable}
        >
          <FieldLegend>Applies to</FieldLegend>
          <div className="flex flex-wrap gap-2">
            {tagCollections.map((collection) => (
              <label
                key={collection}
                className="inline-flex min-h-8 items-center gap-2 rounded-md border border-input px-2.5 text-sm"
              >
                <input
                  type="checkbox"
                  checked={scope.includes(collection)}
                  onChange={() => toggle(collection)}
                />
                {tagCollectionLabels[collection]}
              </label>
            ))}
          </div>
        </FieldSet>
        {(stale || previewChanged) && preview && (
          <Alert>
            <AlertDescription>
              Assignments changed during review. The preview is refreshed.
              Choose again for each item.
            </AlertDescription>
          </Alert>
        )}
        {preview && conflicts.length > 0 && (
          <>
            <div className="flex flex-col gap-1">
              <h3 className="text-sm font-medium">
                Choose which value to keep
              </h3>
              <p className="text-sm text-muted-foreground">
                {conflicts.length}{" "}
                {conflicts.length === 1 ? "item has" : "items have"} multiple{" "}
                {group.name} values. Keep one per item.
              </p>
            </div>
            <TicketTagMoveChoices
              preview={preview}
              movingTag={undefined}
              selected={choices}
              disabled={pending || !!blocked || !!savedAttempt}
              onChange={(values) =>
                setSelection({ basis: preview.basis, values })
              }
            />
          </>
        )}
        {preview && added.length > 0 && conflicts.length === 0 && (
          <p className="text-sm text-muted-foreground">
            Existing values in{" "}
            {added
              .map((collection) => tagCollectionLabels[collection])
              .join(", ")}{" "}
            fit this group.
          </p>
        )}
        {preview && removed.length > 0 && (
          <p className="text-sm text-muted-foreground">
            Existing values in{" "}
            {removed
              .map((collection) => tagCollectionLabels[collection])
              .join(", ")}{" "}
            will stay assigned as ordinary tags.
          </p>
        )}
        {preview && affected > conflicts.length && (
          <p className="text-xs text-muted-foreground">
            {affected - conflicts.length}{" "}
            {affected - conflicts.length === 1
              ? "other item keeps its tags"
              : "other items keep their tags"}
            .
          </p>
        )}
      </div>
    </DialogShell>
  );
}
