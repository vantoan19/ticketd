import { useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { writeDraft } from "./draft-model";
import { equal, valueAt, type Change, type Json } from "./merge";
import type { DraftEditing } from "./use-draft";

const isObject = (value: Json | undefined): value is Record<string, Json> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** A value of the file in plain words. */
function say(value: Json | undefined): string {
  if (value === undefined) return "";
  if (typeof value === "boolean") return value ? "Yes" : "No";
  if (Array.isArray(value)) return value.map(say).join(", ");
  if (!isObject(value)) return String(value);
  return Object.entries(value)
    .map(
      ([key, one]) =>
        `${key.replaceAll("_", " ")}: ${isObject(one) ? `{ ${say(one)} }` : say(one)}`,
    )
    .join("\n");
}

/** What a part was and what it is now; only the entries that differ. */
function sides(was: Json | undefined, now: Json | undefined) {
  if (!isObject(was) || !isObject(now)) return [say(was), say(now)] as const;
  const keys = [...new Set([...Object.keys(was), ...Object.keys(now)])].filter(
    (key) => !equal(was[key], now[key]),
  );
  const pick = (from: Record<string, Json>) =>
    Object.fromEntries(
      keys.flatMap((key) =>
        from[key] === undefined ? [] : [[key, from[key]]],
      ),
    );
  return [say(pick(was)), say(pick(now))] as const;
}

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

  function row(change: Change) {
    const [from, to] = change.order
      ? ["", "In another order"]
      : sides(valueAt(was, change.path), valueAt(now, change.path));
    const id = `tpl-change-${change.id}`;
    return (
      <li key={change.id}>
        <label htmlFor={id}>
          <input
            type="checkbox"
            id={id}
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
          <strong>{change.label}</strong>
        </label>
        <dl>
          <div>
            <dt>Before</dt>
            <dd>{from || "Not there"}</dd>
          </div>
          <div>
            <dt>In the draft</dt>
            <dd>{to || "Taken out"}</dd>
          </div>
        </dl>
      </li>
    );
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent size="md">
        <div className="tpl-review">
          <DialogHeader>
            <DialogTitle>Review changes</DialogTitle>
            <DialogDescription>
              Take the check off, and that part goes back to what it was.
            </DialogDescription>
          </DialogHeader>
          <ul>{changes.map(row)}</ul>
          <DialogFooter>
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={() => setOff(new Set(changes.map(({ id }) => id)))}
            >
              Uncheck all
            </Button>
            <span>Your Workspace stays the same.</span>
            <Button
              type="button"
              variant="outline"
              size="compact"
              onClick={onClose}
            >
              Decide later
            </Button>
            <Button
              type="button"
              size="compact"
              onClick={() => {
                editing.decide(changes.filter(({ id }) => off.has(id)));
                onClose();
              }}
            >
              {kept === 0
                ? "Take all back"
                : kept === 1
                  ? "Keep 1 change"
                  : `Keep ${kept} changes`}
            </Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
  );
}
