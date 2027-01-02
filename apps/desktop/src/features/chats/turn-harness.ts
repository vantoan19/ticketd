// A Chat can change who does its work. What stands outside a Turn is named by the
// Harness of its `turn_id`; only what has none takes the Chat's.
import type { ItemOf, TranscriptItem } from "./client";

export type TurnHarness = NonNullable<ItemOf<"turn">["harness"]>;

/** The Harness of each Turn among `items`, by `turn_id`. */
export function turnHarnesses(
  items: readonly TranscriptItem[],
): ReadonlyMap<string, TurnHarness> {
  const harnesses = new Map<string, TurnHarness>();
  for (const item of items)
    if (item.kind === "turn" && item.harness)
      harnesses.set(item.turn_id, item.harness);
  return harnesses;
}
