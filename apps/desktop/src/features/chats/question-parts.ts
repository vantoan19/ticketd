import type { RequestPart } from "@/features/chats/client";
import type { PartDraft, PartsDraft } from "@/features/chats/question-drafts";

const EMPTY: PartDraft = { values: [], other: "" };

export const partDraft = (draft: PartsDraft | undefined, id: string) =>
  draft?.answers[id] ?? EMPTY;

/** What a part would send: its choices, then what was written beside them. */
export function partValues(part: RequestPart, draft: PartDraft) {
  const written = draft.other.trim();
  // Where one answer is allowed, a choice stands instead of the written one.
  if (!written || (!part.multi_select && draft.values.length))
    return draft.values;
  return [...draft.values, written];
}

/** The open part: the one the person is on, else the first without an answer. */
export function openPart(parts: RequestPart[], draft: PartsDraft | undefined) {
  return (
    parts.find((part) => part.id === draft?.open) ??
    parts.find((part) => !partValues(part, partDraft(draft, part.id)).length) ??
    parts[0]
  );
}

/** How many parts are answered and folded away. */
export function answeredCount(
  parts: RequestPart[],
  draft: PartsDraft | undefined,
) {
  const open = openPart(parts, draft);
  return parts.filter(
    (part) =>
      part !== open && partValues(part, partDraft(draft, part.id)).length,
  ).length;
}
