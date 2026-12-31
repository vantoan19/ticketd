import type { Step } from "@/features/chats/client";
import type { ConnectorCallSummary } from "@/lib/api/bindings/ConnectorCallSummary";
import { connectorName } from "@/lib/api/connector-call";

/** A connector as people know it; a plugin that is gone has no name left to show. */
export function serviceName(
  connector: string,
  installed?: ReadonlyMap<string, string>,
) {
  const name = connectorName(connector, installed);
  return name.startsWith("plugin:") ? "a plugin" : name;
}

/** The web address in an approval's place, such as "Under Notion page https://…". */
export const placeAddress = (place: string) =>
  /https:\/\/\S+$/.exec(place)?.[0];

/** A block the person chose in Settings, which needs no further reason. */
export const blockedInSettings = (change?: ConnectorCallSummary) =>
  change?.outcome === "blocked" &&
  /\bblocked (?:in|by) .*settings/i.test(change.why ?? "");

type ConnectorProblem = {
  /** After the Step's words. */
  outcome: string;
  /** In the counts of a turn. */
  counted: string;
};

/** Why a connector call did not go through, when more is known than "Failed". */
export function connectorProblem(step: Step): ConnectorProblem | undefined {
  const call = step.ticketd?.[0];
  if (!call?.connector) return undefined;
  if (step.state === "blocked")
    return { outcome: "Blocked", counted: "blocked" };
  if (step.state === "unknown")
    return { outcome: "Not confirmed", counted: "not confirmed" };
  if (step.state !== "failed") return undefined;
  if (call.receipt?.summary.outcome === "declined")
    return { outcome: "Declined", counted: "declined" };
  if (call.recovery === "connect")
    return { outcome: "Not connected", counted: "not connected" };
  if (call.recovery)
    return { outcome: "Not signed in", counted: "not signed in" };
  if (call.limit)
    return { outcome: "Limit reached", counted: "over the limit" };
  return undefined;
}

/** "1 declined", "1 not signed in", in the order the problems came up. */
export function connectorProblemCounts(steps: readonly Step[]): string[] {
  const counts = new Map<string, number>();
  for (const step of steps) {
    const counted = connectorProblem(step)?.counted;
    if (counted) counts.set(counted, (counts.get(counted) ?? 0) + 1);
  }
  return [...counts].map(([counted, n]) => `${n} ${counted}`);
}
