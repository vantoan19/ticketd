import { useEffect, useMemo, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FieldLegend, FieldSet } from "@/components/ui/field";
import { useStatusLine } from "@/components/ui/use-status-line";
import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure, sentence } from "@/lib/api/describe-failure";
import {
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

export const collectionLabels: Record<TagCollection, string> = {
  tickets: "Tickets",
  documents: "Documents",
  files: "Files",
};

type PreviewResult =
  | { change: TicketTagMove; preview: TicketTagMovePreview }
  | { change: TicketTagMove; error: string };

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
}: {
  group: TicketTagGroup;
  blocked: string | null;
  opener: React.RefObject<HTMLElement | null>;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [scope, setScope] = useState(group.scope);
  const [read, setRead] = useState<PreviewResult | null>(null);
  const [readAttempt, setReadAttempt] = useState(0);
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [savedAttempt, setSavedAttempt] = useState<{
    id: string;
    choices: TicketTagMoveChoice[];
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
  const previewError = current && "error" in current ? current.error : "";
  const original = preview?.scope_before ?? group.scope;
  const added = scope.filter((collection) => !original.includes(collection));
  const removed = original.filter((collection) => !scope.includes(collection));
  const conflicts = preview?.conflicts ?? [];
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
    setChoices({});
    setStale(false);
    setError("");
  }

  function refresh() {
    setRead(null);
    setReadAttempt((attempt) => attempt + 1);
  }

  async function apply() {
    if (blocked || pending || !change) return;
    if (previewError) {
      refresh();
      return;
    }
    if (!preview || choicesMade !== conflicts.length) return;
    const attempt = savedAttempt ?? {
      id: crypto.randomUUID(),
      choices: conflicts.flatMap(({ reference }) => {
        const tag_id = choices[reference];
        return tag_id ? [{ reference, tag_id }] : [];
      }),
    };
    setSavedAttempt(attempt);
    setPending(true);
    setError("");
    try {
      const result = await ticketTagMovesClient.apply(
        change,
        preview.basis,
        attempt.choices,
        attempt.id,
      );
      const undoId = crypto.randomUUID();
      status.show({
        message: `Updated scope for ${result.destination_name}`,
        undo: async () => {
          try {
            await ticketTagMovesClient.undo(attempt.id, undoId);
            onSaved();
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
      if (toFailure(reason).code === "review_changed") {
        setSavedAttempt(null);
        setStale(true);
        setChoices({});
        refresh();
      } else {
        setError(failureMessage(reason, "apply the scope"));
      }
    } finally {
      setPending(false);
    }
  }

  const blockedReason =
    blocked ??
    (!change
      ? "Choose which collections to change."
      : !preview && !previewError
        ? "Reviewing tag assignments…"
        : preview && !added.length && !removed.length
          ? "The scope is up to date."
          : choicesMade !== conflicts.length
            ? "Choose a value for each item."
            : null);
  return (
    <DialogShell
      open
      title={`Edit scope for ${group.name}`}
      description="An item can have one value from this group in each selected collection."
      busy={pending}
      primaryLabel={
        previewError
          ? "Retry preview"
          : savedAttempt && error
            ? "Retry apply"
            : "Apply scope"
      }
      blockedReason={blockedReason}
      footerLeading={
        conflicts.length ? (
          <span aria-live="polite" className="text-xs text-muted-foreground">
            {choicesMade} of {conflicts.length} choices made
          </span>
        ) : undefined
      }
      error={error || previewError}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      onSubmit={() => void apply()}
      returnFocus={opener}
    >
      <div className="flex flex-col gap-4">
        <FieldSet disabled={pending || !!blocked || !!savedAttempt}>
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
                {collectionLabels[collection]}
              </label>
            ))}
          </div>
        </FieldSet>
        {stale && preview && (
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
              onChange={setChoices}
            />
          </>
        )}
        {preview && added.length > 0 && conflicts.length === 0 && (
          <p className="text-sm text-muted-foreground">
            Existing values in{" "}
            {added.map((collection) => collectionLabels[collection]).join(", ")}{" "}
            fit this group.
          </p>
        )}
        {preview && removed.length > 0 && (
          <p className="text-sm text-muted-foreground">
            Existing values in{" "}
            {removed
              .map((collection) => collectionLabels[collection])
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
