import type { TranscriptItem } from "@/features/chats/client";
import type { RanOn } from "@/features/chats/handover/chat-context";

/**
 * Who ran what, and what went with which message. Nothing is named in a Chat that
 * has had one Harness and no handoff.
 */
export function handoverFacts(items: readonly TranscriptItem[]) {
  const ranOn = new Map<string, RanOn>();
  const sentWith = new Map<string, { handoverId: string; parts: number }>();
  /** The new session a handoff opens: its divider says it already. */
  const covered = new Set<string>();
  let next: Extract<TranscriptItem, { kind: "handover" }> | undefined;
  let changed = false;
  for (const [index, item] of items.entries()) {
    if (item.kind === "handover") {
      changed = true;
      next = item;
      for (const beside of [items[index - 1], items[index + 1]])
        if (beside?.kind === "session" && beside.history === "none")
          covered.add(beside.id);
    } else if (item.kind === "user" && next) {
      sentWith.set(item.id, {
        handoverId: next.handover_id,
        parts: next.parts,
      });
      next = undefined;
    } else if (item.kind === "turn" && item.harness) {
      ranOn.set(item.turn_id, { harness: item.harness, model: item.model });
    }
  }
  const harnesses = new Set([...ranOn.values()].map((one) => one.harness.id));
  if (!changed && harnesses.size < 2) ranOn.clear();
  return { ranOn, sentWith, covered };
}
