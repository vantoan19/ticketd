import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { useStatusLine } from "@/components/ui/use-status-line";
import { Plus } from "@/features/settings/icons";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import { TicketTypeDetails } from "@/features/ticket-types/TicketTypeDetails";
import { CompatibilityWarning, TagConversionOffer } from "./TagConversionOffer";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  ticketTypesClient,
  type SetupChange,
  type SetupPreview,
  type SetupRequest,
  type TicketType,
  type TypeEntries,
} from "@/lib/api/ticket-types";
import { useWrote } from "@/lib/workspace-reads";
import {
  fillWorkflowSetup,
  useWorkflowCounts,
  useWorkflowSetup,
} from "@/lib/workspace-reads/workflow-setup";

type Review =
  | { kind: "create"; preview?: SetupPreview }
  | { kind: "delete" | "turn_back"; type: TicketType; preview?: SetupPreview };

function countLabel(count: number) {
  return `${count} ${count === 1 ? "ticket" : "tickets"}`;
}

export function TicketTypesPage({
  onOpenWorkflow,
}: {
  onOpenWorkflow?: () => void;
}) {
  const types = useWorkflowSetup();
  const counts = useWorkflowCounts(null);
  const wrote = useWrote();
  const line = useStatusLine();
  const [selected, setSelected] = useState<string | null>(null);
  const [returned, setReturned] = useState(false);
  const [review, setReview] = useState<Review | null>(null);
  const [name, setName] = useState("");
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const requestIds = useRef(new Map<string, string>());
  const newButton = useRef<HTMLButtonElement>(null);
  const moreButton = useRef<HTMLButtonElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const rowOpener = useRef<HTMLButtonElement | null>(null);
  const type = types.value?.ticket_types.find(({ id }) => id === selected);

  useLayoutEffect(() => {
    if (returned) (rowOpener.current ?? newButton.current)?.focus();
  }, [returned]);

  function openReview(next: Review) {
    setName("");
    setFailure(null);
    setReview(next);
  }

  function refresh(setup: NonNullable<typeof types.value>) {
    setSelected((id) =>
      setup.ticket_types.some((type) => type.id === id) ? id : null,
    );
    return wrote({ fills: [fillWorkflowSetup(setup)] });
  }

  async function changeSetup(request: SetupRequest) {
    // A retry after an uncertain bridge failure must replay the same write.
    const key = JSON.stringify(request);
    const id = requestIds.current.get(key) ?? crypto.randomUUID();
    requestIds.current.set(key, id);
    const answer = await ticketTypesClient.changeSetup(id, request);
    requestIds.current.delete(key);
    return answer;
  }

  function report(message: string, change: string) {
    const undoId = crypto.randomUUID();
    line.show({
      message,
      undo: async () => {
        const answer = await ticketTypesClient.undoSetup(undoId, change);
        await refresh(answer.setup);
        if (answer.skipped_tickets.length) {
          line.show({
            message: `Undone. ${countLabel(answer.skipped_tickets.length)} kept ${answer.skipped_tickets.length === 1 ? "its" : "their"} newer type.`,
            wrap: true,
          });
        }
      },
    });
  }

  async function apply(review: Review, change: SetupChange) {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setFailure(null);
    try {
      const needsPreview =
        review.kind !== "create" || types.value?.ticket_types.length === 0;
      let preview = review.preview;
      if (!preview && needsPreview) {
        preview = await ticketTypesClient.preview({ changes: [change] });
        if (
          review.kind !== "create" ||
          preview.older_devices.length ||
          preview.inactive_devices.length
        ) {
          setReview({ ...review, preview });
          return;
        }
      }
      const answer = await changeSetup({
        changes: [change],
        ...(preview && { basis: preview.basis }),
      });
      if (answer.kind === "review") {
        setReview({ ...review, preview: answer });
        return;
      }
      void refresh(answer.setup);
      if (review.kind === "create" && change.kind === "save_type") {
        const created = answer.setup.ticket_types.find(
          (type) => type.name === change.entries.name,
        );
        if (created) setSelected(created.id);
      }
      setReview(null);
      report(
        review.kind === "create"
          ? `Created ${name.trim()}`
          : review.kind === "turn_back"
            ? `Turned ${review.type.name} back into a tag`
            : `Deleted ${review.type.name}`,
        answer.change,
      );
    } catch (reason) {
      setFailure(
        describeFailure(
          reason,
          review.kind === "create"
            ? "create the ticket type"
            : review.kind === "turn_back"
              ? "turn the ticket type back into a tag"
              : "delete the ticket type",
        ),
      );
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }

  async function save(change: SetupChange, message: string) {
    const answer = await changeSetup({ changes: [change] });
    if (answer.kind === "review") {
      throw new Error(
        "The ticket type changed. Review the current settings and try again.",
      );
    }
    await refresh(answer.setup);
    report(message, answer.change);
  }

  const meta = sectionMeta("ticket-types");
  const removing = !!review && review.kind !== "create";
  const turningBack = review?.kind === "turn_back";
  const hasPreview = review?.preview !== undefined;
  const pausedAutomations = review?.preview?.affected_automations ?? 0;
  const title = removing
    ? turningBack
      ? `Turn ${review.type.name} back into a tag?`
      : `Delete ${review.type.name}?`
    : "New ticket type";
  const submit = () => {
    if (!review) return;
    void apply(
      review,
      review.kind === "create"
        ? { kind: "save_type", id: null, entries: { name: name.trim() } }
        : {
            kind: review.kind === "turn_back" ? "turn_type_back_into_tag" : "delete_type",
            id: review.type.id,
          },
    );
  };

  return (
    <>
      {type && (
        <TicketTypeDetails
          key={type.id}
          type={type}
          onBack={() => {
            setReturned(true);
            setSelected(null);
          }}
          onSave={(entries: TypeEntries) =>
            save(
              { kind: "save_type", id: type.id, entries },
              entries.name && entries.name !== type.name
                ? `Renamed ${type.name} to ${entries.name}`
                : `Updated ${type.name}`,
            )
          }
          onSaveFields={(field_ids) =>
            save(
              { kind: "set_type_fields", id: type.id, field_ids },
              `Updated fields for ${type.name}`,
            )
          }
          onDelete={() => {
            const next = { kind: "delete", type } as const;
            openReview(next);
            void apply(next, { kind: "delete_type", id: type.id });
          }}
          moreButton={moreButton}
          onTurnBack={() => {
            const next = { kind: "turn_back", type } as const;
            openReview(next);
            void apply(next, { kind: "turn_type_back_into_tag", id: type.id });
          }}
          {...(onOpenWorkflow && { onOpenWorkflow })}
        />
      )}
      <SettingsPage
        {...meta}
        hidden={!!type}
        focusTitle={!returned}
        endSlot={
          <Button
            ref={newButton}
            size="sm"
            variant="outline"
            disabled={!types.value}
            onClick={() => openReview({ kind: "create" })}
          >
            <Plus data-icon="inline-start" />
            New type
          </Button>
        }
      >
        {types.failure && (
          <FailureAlert
            failure={types.failure}
            onRetry={() => void types.retry()}
          />
        )}
        {counts.failure && (
          <FailureAlert
            failure={counts.failure}
            onRetry={() => void counts.retry()}
          />
        )}
        {types.value && (
          <TagConversionOffer
            offer={counts.value?.tag_conversion_offer}
            types={types.value.ticket_types}
            changeSetup={changeSetup}
            fallbackFocus={() => newButton.current}
            onApplied={(answer, count) => {
              void refresh(answer.setup);
              report(
                count === 1 ? "Turned 1 tag into a ticket type" : `Turned ${count} tags into ticket types`,
                answer.change,
              );
            }}
          />
        )}
        {types.value &&
          (types.value.ticket_types.length ? (
            <SettingsList role="list" aria-label="Ticket types">
              {types.value.ticket_types.map((type) => (
                <SettingsRow
                  key={type.id}
                  role="listitem"
                  leading={
                    <SettingsRowTile>
                      <TagChoiceIcon
                        color={type.color}
                        size="tile"
                        icon={
                          type.icon
                            ? { kind: "builtin", glyph: type.icon }
                            : null
                        }
                      />
                    </SettingsRowTile>
                  }
                  title={type.name}
                  description={type.about}
                  detail={
                    counts.value &&
                    countLabel(counts.value.ticket_types[type.id] ?? 0)
                  }
                  openLabel={`Open ${type.name}`}
                  onOpen={(button) => {
                    rowOpener.current = button;
                    setReturned(false);
                    setSelected(type.id);
                  }}
                />
              ))}
            </SettingsList>
          ) : (
            <p className="text-muted-foreground text-sm">
              No ticket types yet.
            </p>
          ))}
        <p className="mt-3 text-muted-foreground text-sm">
          A ticket has one type or none.
        </p>
      </SettingsPage>

      {review && (
        <DialogShell
          open
          onOpenChange={(open) => {
            if (!open) setReview(null);
          }}
          title={title}
          size="sm"
          primaryLabel={
            removing
              ? failure && !hasPreview
                ? "Review tickets"
                : turningBack
                  ? "Turn back into a tag"
                  : "Delete type"
              : "Create type"
          }
          primaryVariant={removing ? "destructive" : "default"}
          {...(!removing && { initialFocus: nameInput })}
          resolveReturnFocus={() => (removing ? moreButton.current : null) ?? newButton.current}
          blockedReason={
            removing
              ? hasPreview || failure
                ? null
                : "Review the affected tickets first."
              : name.trim()
                ? null
                : "Enter a name for the ticket type."
          }
          busy={busy}
          preventDismiss={busy}
          onSubmit={submit}
          error={failure && <FailureAlert failure={failure} size="compact" />}
        >
          {turningBack ? (
            <p className="text-sm">
              {!review.preview
                ? "Checking which tickets use this type…"
                : review.preview.affected_tickets
                  ? `${countLabel(review.preview.affected_tickets)} will use their original tags where available. Their other details stay.`
                  : "This type will be removed from the Workspace. Its original tags will be available on tickets again."}
            </p>
          ) : removing ? (
            <p className="text-sm">
              {!review.preview
                ? "Checking which tickets use this type…"
                : review.preview.affected_tickets
                  ? `${countLabel(review.preview.affected_tickets)} will have no type and keep their other details.`
                  : "Tickets keep their other details. This type will be removed from the Workspace."}
            </p>
          ) : (
            <label className="grid gap-2 text-sm font-medium">
              Name
              <Input
                ref={nameInput}
                value={name}
                readOnly={busy}
                onChange={(event) => {
                  setName(event.target.value);
                  setReview({ kind: "create" });
                  setFailure(null);
                }}
              />
            </label>
          )}
          {removing && pausedAutomations > 0 && (
            <p className="text-sm">
              {pausedAutomations === 1
                ? "1 Automation that uses this type will switch off."
                : `${pausedAutomations} Automations that use this type will switch off.`}
            </p>
          )}
          {review.preview && <CompatibilityWarning preview={review.preview} />}
        </DialogShell>
      )}
    </>
  );
}
