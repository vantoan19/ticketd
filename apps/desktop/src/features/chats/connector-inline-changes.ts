import { diffWords, type DiffPart } from "@/features/sync-review/text-diff";

type Change = { kind: "same" | "removed" | "added"; text: string };

/** The space a text ends with; a text that is only space is a change of its own. */
const ending = (text: string) =>
  text.trim() ? text.slice(text.trimEnd().length) : "";

/** Two texts as one: the words they share, with each replaced run before its replacement. */
export function inlineChanges(before: string, after: string): Change[] {
  const words = diffWords(before, after);
  // Two different sentences read better whole than around a word they share.
  const shared = words.before.reduce(
    (total, { changed, text }) => total + (changed ? 0 : text.trim().length),
    0,
  );
  if (before && after && shared < Math.min(before.length, after.length) / 4)
    return [
      { kind: "removed", text: before },
      { kind: "same", text: before.includes("\n") ? "\n" : " " },
      { kind: "added", text: after },
    ];
  const found: Change[] = [];
  let removed = "";
  let added = "";
  const flush = () => {
    // The space after a changed run belongs to the sentence, not to the change.
    const end =
      removed && added && ending(removed) !== ending(added)
        ? ""
        : ending(added || removed);
    const push = (kind: Change["kind"], text: string) => {
      if (text) found.push({ kind, text });
    };
    push("removed", removed.slice(0, removed.length - end.length));
    push("same", removed && added ? " " : "");
    push("added", added.slice(0, added.length - end.length));
    push("same", end);
    removed = "";
    added = "";
  };
  const left: DiffPart[] = words.before.map((part) => ({ ...part }));
  const right: DiffPart[] = words.after.map((part) => ({ ...part }));
  while (left.length || right.length) {
    if (left[0]?.changed) removed += left.shift()!.text;
    else if (right[0]?.changed) added += right.shift()!.text;
    else {
      const [a, b] = [left[0], right[0]];
      if (!a || !b) break;
      const text = a.text.length < b.text.length ? a.text : b.text;
      a.text = a.text.slice(text.length);
      b.text = b.text.slice(text.length);
      if (!a.text) left.shift();
      if (!b.text) right.shift();
      // A space between two changed words joins them into one run.
      if (!text.trim() && removed && added && (left[0] || right[0])) {
        removed += text;
        added += text;
      } else {
        flush();
        found.push({ kind: "same", text });
      }
    }
  }
  flush();
  return found;
}
