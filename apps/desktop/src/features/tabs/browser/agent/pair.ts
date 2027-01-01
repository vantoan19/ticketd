/** Which two browsers a tab shows side by side, and which of its places each has. */
import type { AgentBrowser } from "@/lib/api/agent-browsers";
import type { AgentBrowserSlot } from "../../tab-targets";
import { isEnded } from "./store";

/** Has a page or gets one now: one that waits for a free browser has none. */
const running = (browser: AgentBrowser) =>
  !isEnded(browser) && browser.stage !== "queued";

const slot = ({ id, chat, agent }: AgentBrowser): AgentBrowserSlot => ({
  id,
  chat,
  agent,
});

/**
 * `own` and another one, in the order in which they were opened (the list's).
 * Null while there is no other one to show.
 */
export function bothOf(own: string, browsers: readonly AgentBrowser[]) {
  const mine = browsers.find((one) => one.id === own);
  const other = browsers.find((one) => one.id !== own && running(one));
  if (!mine || !running(mine) || !other) return null;
  const slots = browsers
    .filter((one) => one === mine || one === other)
    .map(slot);
  return { slots, own: slots.findIndex((one) => one.id === own) };
}

/**
 * An ended browser keeps its place until its Chat has a new one. Returns the
 * same array while nothing changes.
 */
export function pairSlots(
  slots: readonly AgentBrowserSlot[],
  browsers: readonly AgentBrowser[],
): readonly AgentBrowserSlot[] {
  let next = slots;
  for (const [place, held] of slots.entries()) {
    if (browsers.some((one) => one.id === held.id && !isEnded(one))) continue;
    const free = browsers.filter(
      (one) =>
        running(one) &&
        one.chat === held.chat &&
        !next.some((taken) => taken.id === one.id),
    );
    const taker = free.find((one) => one.agent === held.agent) ?? free[0];
    if (taker) next = next.map((old, at) => (at === place ? slot(taker) : old));
  }
  return next;
}
