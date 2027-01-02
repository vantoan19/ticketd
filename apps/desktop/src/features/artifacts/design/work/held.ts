/** Why a Chat holds what waits for it, in the Chat's own words. */
import type { WorkJob } from "./context";

export function heldBecause({ chat }: WorkJob): string | null {
  // While a turn runs, what waits is simply next.
  if (!chat || chat.activity === "working" || chat.activity === "waiting")
    return null;
  const title = chat.problem && !chat.problem.past ? chat.problem.title : null;
  if (title) return /[.?!]$/.test(title) ? title : `${title}.`;
  return chat.queue_paused ? "This Chat’s queue is paused." : null;
}
