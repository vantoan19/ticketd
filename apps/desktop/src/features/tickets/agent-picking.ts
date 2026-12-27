/** Which ticket's Agent picker is asked for, and where it opens. */
import { useSyncExternalStore } from "react";
import type { AssignedAgent } from "@/lib/api/client";

export type AgentPicking = {
  reference: string;
  /** A ticket's Properties group (it opens its own picker), a card or a row. */
  anchor: HTMLElement;
};

let picking: AgentPicking | null = null;
const listeners = new Set<() => void>();

function set(next: AgentPicking | null) {
  picking = next;
  for (const listener of listeners) listener();
}

export function openAgentPicker(reference: string, anchor: HTMLElement) {
  set({ reference, anchor });
}

export function stopPickingAgent() {
  set(null);
}

let wantsNewAgent = false;

/** Any picker asks; the host, which can open the Agents page, answers. */
export function askForNewAgent(wanted = true) {
  wantsNewAgent = wanted;
  for (const listener of listeners) listener();
}

/** The visible Properties group of a ticket, when one is on screen. */
export function ticketProperties(reference: string): HTMLElement | undefined {
  return [
    ...document.querySelectorAll<HTMLElement>("[data-agent-properties]"),
  ].find(
    (group) =>
      group.dataset.agentProperties === reference &&
      !group.closest("[hidden], [inert]"),
  );
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useAgentPicking(): AgentPicking | null {
  return useSyncExternalStore(subscribe, () => picking);
}

export function useNewAgentWanted(): boolean {
  return useSyncExternalStore(subscribe, () => wantsNewAgent);
}

/** The name to show, also for an Agent that has not arrived from another desktop. */
export function assignedName(agent: AssignedAgent) {
  return agent.name || "Agent";
}
