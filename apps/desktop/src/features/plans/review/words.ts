import type {
  OpenPlanTicket,
  PlanChangeRoute,
  PlanReview,
} from "@/lib/api/plan-reviews";

/** "T-1", "T-1 and T-2", "T-1, T-2 and T-3". */
export function listed(names: readonly string[]): string {
  if (names.length < 2) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}

/** What "once at the end" does with an open ticket. */
export function onceSentence({ reference, once }: OpenPlanTicket): string {
  switch (once) {
    case "closes":
      return `${reference} goes to Done when the Agent's check passes.`;
    case "waits":
      return `${reference} waits for you, as it does now.`;
    case "always_asks":
      return `${reference} waits for you. Its review always asks you.`;
    case "unchecked":
      return `${reference} waits for you. No Agent checks it.`;
  }
}

/** Who closed which of the tickets a report saw. */
export function closedBy(
  tickets: NonNullable<PlanReview["report"]>["tickets"],
): string[] {
  const byAgent = new Map<string, string[]>();
  for (const { closed_by, reference } of tickets) {
    if (!closed_by) continue;
    byAgent.set(closed_by, [...(byAgent.get(closed_by) ?? []), reference]);
  }
  return [...byAgent].map(
    ([agent, references]) =>
      `${agent} checked and closed ${listed(references)}`,
  );
}

/** "Goes to Needs triage, where Tess starts by itself". */
export function routeSentence({
  step,
  agent,
  starts_by_itself: byItself,
}: PlanChangeRoute): string {
  if (!step) return "";
  if (!agent) return `Goes to ${step}`;
  return byItself
    ? `Goes to ${step}, where ${agent} starts by itself`
    : `Goes to ${step}, where you start ${agent}`;
}

/** The report's first paragraph, and the rest. */
export function headline(brief: string): { lead: string; rest: string } {
  const [lead = "", ...rest] = brief.trim().split("\n");
  return { lead, rest: rest.join("\n").trim() };
}
