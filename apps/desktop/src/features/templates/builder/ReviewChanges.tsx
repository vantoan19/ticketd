import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { TextChanges } from "@/features/agents/TextChanges";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import "@/features/agents/proposals.css";
import { writeDraft, same } from "./draft-model";
import { valueAt, type Change, type Json } from "./merge";
import { lines, type Line } from "./review-words";
import type { DraftEditing } from "./use-draft";

const ICONS = {
  type: "Shapes",
  workflow: "Workflow",
  step: "Workflow",
  field: "SlidersHorizontal",
  tag: "Tag",
  instruction: "FileText",
  agent: "Bot",
  example: "FileText",
  other: "FileText",
} as const;

/**
 * The Chat's changes, each kept until you take its check off. Deciding is one
 * change to the draft, so it can be undone like any other.
 */
export function ReviewChanges({
  editing,
  onClose,
}: {
  editing: DraftEditing;
  onClose: () => void;
}) {
  const { changes, before, draft } = editing;
  const [off, setOff] = useState<ReadonlySet<string>>(new Set());
  const was = before ? (JSON.parse(before) as Json) : null;
  const now = JSON.parse(writeDraft(draft)) as Json;
  const kept = changes.filter(({ id }) => !off.has(id)).length;

  /** The field's own entry, for a change that brought the field with it. */
  function field(
    change: Change,
  ): [Json | undefined, Json | undefined] | undefined {
    const path = change.also?.find(
      ([first]) => first && "key" in first && first.key === "fields",
    );
    return change.kind === "field" && path
      ? [valueAt(was, path), valueAt(now, path)]
      : undefined;
  }

  function said(line: Line, index: number) {
    return (
      <div key={index} className="tpl-said">
        {line.title && <span className="tpl-said-title">{line.title}</span>}
        {line.kind === "text" ? (
          <TextChanges before={line.before} after={line.after} />
        ) : (
          <dl>
            <div>
              <dt>Before</dt>
              <dd>{line.before || <i>Not there</i>}</dd>
            </div>
            <DesktopIcon name="ArrowRight" size={14} />
            <div data-now="">
              <dt>In the draft</dt>
              <dd>{line.after || <i>Taken out</i>}</dd>
            </div>
          </dl>
        )}
      </div>
    );
  }

  function row(change: Change) {
    const id = `tpl-change-${change.id}`;
    const type =
      change.kind === "type"
        ? draft.types.find((one) => same(one.name, change.name))
        : undefined;
    return (
      <li key={change.id}>
        <label htmlFor={id}>
          <input
            type="checkbox"
            id={id}
            aria-label={change.label}
            checked={!off.has(change.id)}
            onChange={({ target: { checked } }) =>
              setOff((set) => {
                const next = new Set(set);
                if (checked) next.delete(change.id);
                else next.add(change.id);
                return next;
              })
            }
          />
          {type ? (
            <TagChoiceIcon
              color={type.color ?? "neutral"}
              icon={type.icon ? { kind: "builtin", glyph: type.icon } : null}
              size="small"
            />
          ) : (
            <DesktopIcon name={ICONS[change.kind]} size={16} />
          )}
          {change.group && <small>{change.group} ·</small>}
          <span>{change.name}</span>
        </label>
        {lines(
          change,
          valueAt(was, change.path),
          valueAt(now, change.path),
          field(change),
        ).map(said)}
      </li>
    );
  }

  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      size="lg"
      title="Review changes"
      description="Take the check off, and that part goes back to what it was."
      primaryLabel={
        kept === 0
          ? "Take all back"
          : kept === 1
            ? "Keep 1 change"
            : `Keep ${kept} changes`
      }
      cancelLabel="Decide later"
      blockedReason={null}
      // The button that opened this goes once everything is decided.
      resolveReturnFocus={() =>
        document.querySelector<HTMLElement>(".tpl-chat textarea")
      }
      footerLeading={
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={() => setOff(new Set(changes.map(({ id }) => id)))}
        >
          Uncheck all
        </Button>
      }
      footerNote={
        <span className="tpl-review-note">Your Workspace stays the same.</span>
      }
      onSubmit={() => {
        editing.decide(changes.filter(({ id }) => off.has(id)));
        onClose();
      }}
    >
      <ul className="tpl-review">{changes.map(row)}</ul>
    </DialogShell>
  );
}
