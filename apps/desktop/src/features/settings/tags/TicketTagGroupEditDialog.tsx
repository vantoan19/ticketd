import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type RefObject,
} from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { TagPicker } from "@/components/ui/tag-picker";
import { useStatusLine } from "@/components/ui/use-status-line";
import { BridgeFailure, toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  type TicketTagGroup,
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
  | { kind: "add-tag"; group: TicketTagGroup }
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
  "The move changed. Review the updated tickets before applying.";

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
  if (!memberships.length)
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
}: {
  edit: TicketTagGroupEdit;
  vocabulary: TicketTagVocabulary;
  blocked: string | null;
  opener: RefObject<HTMLElement | null>;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [name, setName] = useState("");
  const [names, setNames] = useState<string[]>([]);
  const [read, setRead] = useState<PreviewRead | null>(null);
  const [readAttempt, setReadAttempt] = useState(0);
  const [review, setReview] = useState<Review | null>(null);
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [attempt, setAttempt] = useState<Attempt | null>(null);
  const [needsRefresh, setNeedsRefresh] = useState(false);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const status = useStatusLine();
  const creating = edit.kind === "new-group";
  const moving = edit.kind === "move";
  const tagName = moving ? edit.tag.name : names[0];
  const suggested = vocabulary.tags.filter(
    (tag) => edit.kind !== "add-tag" || tag.group_id !== edit.group.id,
  );
  const change = useMemo<TicketTagMove | null>(() => {
    if (edit.kind === "move") {
      return { destination: edit.destination, tags: [tagMembership(edit.tag)] };
    }
    if (edit.kind === "add-tag") {
      const tag = names[0] ? findTag(vocabulary.tags, names[0]) : undefined;
      if (!tag || tag.group_id === edit.group.id) return null;
      return {
        destination: { kind: "group", id: edit.group.id },
        tags: [tagMembership(tag)],
      };
    }
    if (!name.trim()) return null;
    const tags = [];
    const newTags = [];
    for (const item of names) {
      const existing = findTag(vocabulary.tags, item);
      if (existing) tags.push(tagMembership(existing));
      else newTags.push(item);
    }
    return tags.length
      ? { destination: { kind: "new_group", name, new_tags: newTags }, tags }
      : null;
  }, [edit, name, names, vocabulary.tags]);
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
        const count = result.changed_tickets;
        const affected = result.affected_tickets;
        const undoId = crypto.randomUUID();
        status.show({
          message:
            summary +
            (count
              ? ` and changed ${affectedTickets(count)}`
              : affected
                ? ` · ${affectedTickets(affected)} affected`
                : ""),
          undo: async () => {
            try {
              await ticketTagMovesClient.undo(submission.id, undoId);
              status.show({ message: "Undid the tag move" });
              onSaved();
            } catch (reason) {
              if (toFailure(reason).kind !== "conflict") throw reason;
              status.show({
                tone: "error",
                message: describe(reason, "undo the tag move"),
              });
            }
          },
        });
        onSaved();
      } catch (reason) {
        const failure = toFailure(reason);
        if (failure.code === "review_changed") {
          setAttempt(null);
          await refreshReview(review);
        } else {
          setError(describe(reason, "save the tag move"));
        }
      } finally {
        setPending(false);
      }
    },
    [creating, tagName, onSaved, refreshReview, status],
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
    if (change) {
      if (!formReview) return;
      if (formReview.preview.conflicts.length || formReview.change !== change)
        setReview(formReview);
      else await submit(formReview, { id: crypto.randomUUID(), choices: [] });
      return;
    }
    setPending(true);
    setError("");
    try {
      if (edit.kind === "new-group")
        await ticketTagGroupsClient.create(name, names);
      if (edit.kind === "add-tag" && tagName)
        await ticketTagGroupsClient.addTag(edit.group.id, tagName);
      onSaved();
    } catch (reason) {
      setError(describe(reason, creating ? "create the group" : "add the tag"));
    } finally {
      setPending(false);
    }
  }

  const destination =
    review?.preview.destination_name ?? (moving ? edit.name : null);
  const missing =
    review?.preview.conflicts.filter(({ reference }) => !choices[reference])
      .length ?? 0;
  const remaining = review
    ? review.preview.affected_tickets - review.preview.conflicts.length
    : 0;
  const conflicts = review?.preview.conflicts.length ?? 0;
  const title =
    reviewing && creating
      ? `Choose tags for ${destination}`
      : moving || reviewing
        ? `Move ${tagName ?? "tag"} to ${destination}?`
        : creating
          ? "New group"
          : `Add tag to ${edit.group.name}`;
  const primary = attempt
    ? "Retry move"
    : needsRefresh
      ? "Refresh preview"
      : previewError && !reviewing
        ? "Retry preview"
        : creating
          ? "Create group"
          : moving || reviewing
            ? `Move ${tagName ?? "tag"}`
            : "Add tag";
  const waitingForPreview = change && !readyRead && !review;
  const formComplete = creating ? !!name.trim() : !!tagName;
  const disabled =
    blocked ??
    (pending
      ? ""
      : waitingForPreview
        ? "Reviewing ticket assignments…"
        : reviewing
          ? !attempt && !needsRefresh && missing
            ? `Choose for ${affectedTickets(missing)}.`
            : null
          : formComplete
            ? null
            : "");
  const footerNote =
    reviewing && remaining
      ? `${affectedTickets(remaining)} move without changes to their tags.`
      : !reviewing && formPreview
        ? `${affectedTickets(formPreview.affected_tickets)} ${formPreview.affected_tickets === 1 ? "gets" : "get"} a value in ${formPreview.destination_name}.`
        : undefined;
  const reviewTag = moving
    ? edit.tag
    : tagName
      ? findTag(vocabulary.tags, tagName)
      : undefined;

  return (
    <DialogShell
      open
      title={title}
      description={
        reviewing
          ? conflicts
            ? `${affectedTickets(conflicts)} ${conflicts === 1 ? "has" : "have"} ${creating ? "competing values" : `another ${destination?.toLowerCase() ?? "value"}`}. Choose the one each ticket keeps.`
            : "Review the updated move before applying."
          : creating
            ? "A ticket gets at most one tag from a group."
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
      returnFocus={opener}
    >
      {review ? (
        <TicketTagMoveChoices
          preview={review.preview}
          movingTag={creating ? undefined : reviewTag}
          selected={choices}
          disabled={pending || !!blocked || !!attempt || needsRefresh}
          onChange={setChoices}
        />
      ) : !moving ? (
        <FieldGroup>
          {creating && (
            <Field>
              <FieldLabel htmlFor="ticket-tag-group-name">
                Group name
              </FieldLabel>
              <Input
                id="ticket-tag-group-name"
                value={name}
                maxLength={100}
                placeholder="Type"
                disabled={pending || !!blocked}
                onChange={(event) => {
                  setName(event.target.value);
                  setError("");
                }}
              />
            </Field>
          )}
          <Field>
            <FieldLabel>{creating ? "Tags" : "Tag"}</FieldLabel>
            <TagPicker
              label={creating ? "Tags" : "Tag"}
              values={names}
              placeholder={creating ? "Add tags" : "Choose or create a tag"}
              suggestions={suggested.map((tag) => tag.name)}
              disabled={pending || !!blocked}
              onChange={(next) => {
                setNames(creating ? next : next.slice(-1));
                setError("");
              }}
            />
          </Field>
        </FieldGroup>
      ) : null}
    </DialogShell>
  );
}
