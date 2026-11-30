import { useCallback, useEffect, useMemo, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { TagPicker } from "@/components/ui/tag-picker";
import { useStatusLine } from "@/components/ui/use-status-line";
import { BridgeFailure, toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import {
  ticketTagMovesClient,
  type TicketTagMove,
  type TicketTagMoveChoice,
  type TicketTagMoveDestination,
  type TicketTagMovePreview,
} from "@/lib/api/ticket-tag-moves";
import { TicketTagMoveChoices } from "./TicketTagMoveChoices";

type Tag = TicketTagVocabulary["tags"][number];
export type TicketTagGroupEdit =
  | { kind: "new-group" }
  | {
      kind: "move";
      tag: Tag;
      destination: TicketTagMoveDestination;
      name: string;
    };

type Review = { change: TicketTagMove; preview: TicketTagMovePreview };
type Attempt = { id: string; choices: TicketTagMoveChoice[] };
type PreviewRead =
  | { change: TicketTagMove; review: Review }
  | { change: TicketTagMove; error: string };

const updatedReview =
  "The move changed. Review the updated assignments before applying.";
const reservedGroupNames = new Set([
  "status",
  "availability",
  "plan",
  "project",
  "tags",
  "parent",
]);

function describe(reason: unknown, action: string) {
  const failure = describeFailure(reason, action, { readable: true });
  if (failure.code === "conflict")
    return `${failure.title}. ${toFailure(reason).message}.`;
  return `${failure.title}. ${failure.sentence}`;
}

function affectedTickets(count: number) {
  return `${count} ${count === 1 ? "ticket" : "tickets"}`;
}

function tagMembership({ id, group_id }: Tag) {
  return { id, group_id };
}

function findTag(tags: Tag[], name: string) {
  return tags.find((tag) => tag.name === name.trim().toLowerCase());
}

async function previewCurrentMembership({
  destination,
  tags,
}: TicketTagMove): Promise<Review> {
  const vocabulary = await ticketTagGroupsClient.read();
  const current = new Map(vocabulary.tags.map((tag) => [tag.id, tag]));
  const destinationId =
    destination.kind === "group"
      ? destination.id
      : destination.kind === "other_tags"
        ? null
        : undefined;
  const memberships = tags.flatMap(({ id }) => {
    const tag = current.get(id);
    if (!tag)
      throw new BridgeFailure(
        "conflict",
        "A selected tag is no longer available",
      );
    return tag.group_id === destinationId ? [] : [tagMembership(tag)];
  });
  if (!memberships.length && destination.kind !== "new_group")
    throw new BridgeFailure(
      "conflict",
      "The selected tags are already in the destination",
    );
  const change = { destination, tags: memberships };
  return { change, preview: await ticketTagMovesClient.preview(change) };
}

async function previewMove(change: TicketTagMove): Promise<Review> {
  try {
    return { change, preview: await ticketTagMovesClient.preview(change) };
  } catch (reason) {
    if (toFailure(reason).code !== "review_changed") throw reason;
    return previewCurrentMembership(change);
  }
}

export function TicketTagGroupEditDialog({
  edit,
  vocabulary,
  blocked,
  opener,
  onClose,
  onSaved,
  onRefresh,
}: {
  edit: TicketTagGroupEdit;
  vocabulary: TicketTagVocabulary;
  blocked: string | null;
  opener: HTMLElement | null;
  onClose: () => void;
  onSaved: () => void;
  onRefresh: () => void;
}) {
  const [name, setName] = useState("");
  const [names, setNames] = useState<string[]>([]);
  const [read, setRead] = useState<PreviewRead | null>(null);
  const [readAttempt, setReadAttempt] = useState(0);
  const [review, setReview] = useState<Review | null>(null);
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [attempt, setAttempt] = useState<Attempt | null>(null);
  const [needsRefresh, setNeedsRefresh] = useState(false);
  const [moveNeedsAttention, setMoveNeedsAttention] = useState(false);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const status = useStatusLine();
  const creating = edit.kind === "new-group";
  const moving = edit.kind === "move";
  const tagName = moving ? edit.tag.name : undefined;
  const trimmedName = name.trim();
  const reservedName = reservedGroupNames.has(trimmedName.toLowerCase());
  const duplicateName = vocabulary.groups.some(
    (group) => group.name.toLowerCase() === trimmedName.toLowerCase(),
  );
  const nameError = reservedName
    ? `${trimmedName} is already a filter. Choose another name.`
    : duplicateName
      ? `There's already a group named ${trimmedName}.`
      : null;
  const change = useMemo<TicketTagMove | null>(() => {
    if (edit.kind === "move") {
      return { destination: edit.destination, tags: [tagMembership(edit.tag)] };
    }
    if (!trimmedName || nameError) return null;
    const tags = [];
    const newTags = [];
    for (const item of names) {
      const existing = findTag(vocabulary.tags, item);
      if (existing) tags.push(tagMembership(existing));
      else newTags.push(item);
    }
    return {
      destination: { kind: "new_group", name: trimmedName, new_tags: newTags },
      tags,
    };
  }, [edit, trimmedName, nameError, names, vocabulary.tags]);
  const readyRead = read?.change === change ? read : null;
  const formReview =
    readyRead && "review" in readyRead ? readyRead.review : null;
  const formPreview = formReview?.preview;
  const previewError = readyRead && "error" in readyRead ? readyRead.error : "";
  const reviewing = review !== null;

  const refreshReview = useCallback(async ({ change, preview }: Review) => {
    setNeedsRefresh(true);
    setPending(true);
    try {
      const current = await previewCurrentMembership(change);
      const old = new Map(
        preview.conflicts.map(({ reference, candidates }) => [
          reference,
          JSON.stringify(candidates.map(({ id }) => id)),
        ]),
      );
      setChoices((selected) =>
        Object.fromEntries(
          current.preview.conflicts.flatMap(({ reference, candidates }) =>
            selected[reference] &&
            old.get(reference) ===
              JSON.stringify(candidates.map(({ id }) => id))
              ? [[reference, selected[reference]]]
              : [],
          ),
        ),
      );
      setReview(current);
      setError(updatedReview);
      setNeedsRefresh(false);
    } catch (reason) {
      setError(describe(reason, "refresh the move review"));
    } finally {
      setPending(false);
    }
  }, []);

  const submit = useCallback(
    async (review: Review, submission: Attempt) => {
      setAttempt(submission);
      setReview(review);
      setPending(true);
      setError("");
      try {
        const result = await ticketTagMovesClient.apply(
          review.change,
          review.preview.basis,
          submission.choices,
          submission.id,
        );
        const summary = creating
          ? `Created ${result.destination_name}`
          : `Moved ${tagName ?? "tag"} to ${result.destination_name}`;
        const count =
          result.changed_tickets +
          result.changed_documents +
          result.changed_files;
        const affected =
          result.changed_documents || result.changed_files
            ? `${count} ${count === 1 ? "item" : "items"}`
            : affectedTickets(count);
        const undoId = crypto.randomUUID();
        status.show({
          message:
            summary + (!creating && count ? ` and changed ${affected}` : ""),
          undo: async () => {
            try {
              await ticketTagMovesClient.undo(submission.id, undoId);
              status.show({
                message: creating
                  ? `Undid creating ${result.destination_name}`
                  : "Undid the tag move",
              });
              onRefresh();
            } catch (reason) {
              if (toFailure(reason).kind !== "conflict") throw reason;
              status.show({
                tone: "error",
                message: describe(
                  reason,
                  creating ? "undo creating the group" : "undo the tag move",
                ),
              });
            }
          },
        });
        onSaved();
      } catch (reason) {
        const failure = toFailure(reason);
        if (!creating) setMoveNeedsAttention(true);
        if (failure.code === "review_changed") {
          setAttempt(null);
          await refreshReview(review);
        } else {
          if (creating && failure.kind === "conflict") {
            setAttempt(null);
            setReview(null);
            setRead(null);
            setChoices({});
          }
          setError(
            describe(
              reason,
              creating ? "create the group" : "save the tag move",
            ),
          );
        }
      } finally {
        setPending(false);
      }
    },
    [creating, tagName, onSaved, onRefresh, refreshReview, status],
  );

  useEffect(() => {
    if (!change || reviewing || blocked) return;
    let active = true;
    void previewMove(change).then(
      (review) => {
        if (!active) return;
        if (!moving) {
          setRead({ change, review });
          return;
        }
        if (review.change !== change) {
          setMoveNeedsAttention(true);
          setReview(review);
          setError(updatedReview);
        } else if (review.preview.conflicts.length) {
          setReview(review);
        } else {
          void submit(review, { id: crypto.randomUUID(), choices: [] });
        }
      },
      (reason: unknown) => {
        if (active)
          setRead({ change, error: describe(reason, "preview the tag move") });
      },
    );
    return () => {
      active = false;
    };
  }, [change, moving, reviewing, readAttempt, blocked, submit]);

  async function save() {
    if (pending || blocked) return;
    if (review) {
      if (needsRefresh) {
        await refreshReview(review);
        return;
      }
      if (attempt) {
        await submit(review, attempt);
        return;
      }
      const selected = review.preview.conflicts.flatMap(({ reference }) => {
        const tag_id = choices[reference];
        return tag_id ? [{ reference, tag_id }] : [];
      });
      if (selected.length === review.preview.conflicts.length) {
        await submit(review, { id: crypto.randomUUID(), choices: selected });
      }
      return;
    }
    if (previewError) {
      setRead(null);
      setReadAttempt((value) => value + 1);
      return;
    }
    if (!formReview) return;
    if (formReview.preview.conflicts.length || formReview.change !== change)
      setReview(formReview);
    else await submit(formReview, { id: crypto.randomUUID(), choices: [] });
  }

  const destination =
    review?.preview.destination_name ?? (moving ? edit.name : null);
  const missing =
    review?.preview.conflicts.filter(({ reference }) => !choices[reference])
      .length ?? 0;
  const conflicts = review?.preview.conflicts.length ?? 0;
  const otherCollections = !!(
    review?.preview.affected_documents || review?.preview.affected_files
  );
  const remaining = review
    ? review.preview.affected_tickets +
      review.preview.affected_documents +
      review.preview.affected_files -
      conflicts
    : 0;
  const affected = (count: number) =>
    otherCollections
      ? `${count} ${count === 1 ? "item" : "items"}`
      : affectedTickets(count);
  const title = moving
    ? `Move ${tagName} to ${destination}?`
    : conflicts
      ? `Each ticket keeps one ${destination?.toLowerCase()}`
      : "New group";
  const primary =
    attempt && (!pending || moveNeedsAttention)
      ? creating
        ? "Retry creation"
        : "Retry move"
      : needsRefresh
        ? "Refresh preview"
        : previewError && !reviewing
          ? "Retry preview"
          : creating
            ? "Create group"
            : `Move ${tagName}`;
  const waitingForPreview = change && !readyRead && !review;
  const disabled =
    blocked ??
    (pending
      ? ""
      : waitingForPreview
        ? "Reviewing tag assignments…"
        : reviewing && !attempt && !needsRefresh && missing
          ? `Choose for ${affected(missing)}.`
          : creating && !reviewing && nameError
            ? nameError
            : creating && !trimmedName
              ? "Name the group to create it."
              : null);
  const footerNote =
    moving && reviewing
      ? `The other ${affected(remaining)} with ${tagName} just ${remaining === 1 ? "moves" : "move"}.`
      : !reviewing && formPreview && names.length
        ? `${affectedTickets(formPreview.affected_tickets)} ${formPreview.affected_tickets === 1 ? "gets" : "get"} a ${formPreview.destination_name}.`
        : undefined;
  const conflictIntro = creating
    ? `${affected(conflicts)} ${conflicts === 1 ? "has" : "have"} more than one of these tags.`
    : `${affected(conflicts)} already ${conflicts === 1 ? "has" : "have"} another ${destination?.toLowerCase()}.`;

  // The first conflict-free move can apply in the background. Keep its dialog
  // mounted once it needs attention, including while retrying the apply.
  if (
    moving &&
    !conflicts &&
    !moveNeedsAttention &&
    !previewError &&
    !blocked &&
    readAttempt === 0
  )
    return null;

  return (
    <DialogShell
      open
      title={title}
      description={
        conflicts
          ? `${conflictIntro} Choose the one each keeps. The other comes off that ${otherCollections ? "item" : "ticket"}.`
          : creating
            ? "A ticket gets at most one tag from a group."
            : reviewing
              ? "Review the updated move before applying."
              : ""
      }
      primaryLabel={primary}
      blockedReason={disabled}
      footerNote={footerNote}
      error={error || previewError}
      busy={pending}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      onSubmit={() => void save()}
      resolveReturnFocus={() => opener}
    >
      {review && (moving || conflicts > 0) ? (
        <TicketTagMoveChoices
          preview={review.preview}
          movingTag={moving ? edit.tag : undefined}
          selected={choices}
          disabled={pending || !!blocked || !!attempt || needsRefresh}
          onChange={setChoices}
        />
      ) : !moving ? (
        <FieldGroup>
          <Field data-invalid={!!nameError || undefined}>
            <FieldLabel htmlFor="ticket-tag-group-name">Name</FieldLabel>
            <Input
              id="ticket-tag-group-name"
              value={name}
              maxLength={100}
              placeholder="Type"
              aria-invalid={!!nameError || undefined}
              disabled={pending || !!blocked || reviewing}
              onChange={(event) => {
                setName(event.target.value);
                setError("");
              }}
            />
          </Field>
          <Field>
            <FieldLabel>Tags</FieldLabel>
            <TagPicker
              label="Tags"
              values={names}
              placeholder="bug, design…"
              suggestions={vocabulary.tags.map((tag) => tag.name)}
              disabled={pending || !!blocked || reviewing}
              onChange={(next) => {
                setNames(next);
                setError("");
              }}
            />
          </Field>
        </FieldGroup>
      ) : null}
    </DialogShell>
  );
}
