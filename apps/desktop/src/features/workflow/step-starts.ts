/** Which steps start their Agent by itself, and what an Agent may do at one. */
import type { HarnessInfo } from "@/features/chats/client";
import { stepsClient } from "@/lib/api/steps";
import type { StepWho } from "@/lib/api/workflow-contract";
import { read, useRead } from "@/lib/workspace-reads";

export type AgentWho = Extract<StepWho, { kind: "agent" }>;
export type Access = AgentWho["access"];

export const ACCESS: { value: Access; label: string; does: string }[] = [
  {
    value: "read",
    label: "Read only",
    does: "Changes no files. It can write on its ticket.",
  },
  {
    value: "check",
    label: "Read changes and run checks",
    does: "Reads the change and runs tests, without editing it.",
  },
  {
    value: "edit",
    label: "Edit files and run commands",
    does: "Works in the ticket’s own folder, on its own branch.",
  },
];

export const accessLabel = (access: Access) =>
  ACCESS.find(({ value }) => value === access)?.label ?? access;

/** How far the commands of an app reach at a step that runs any. */
export function commandReach(
  app: HarnessInfo | undefined,
  access: Access,
): string | null {
  if (!app?.unattended || access === "read") return null;
  return app.unattended.edits_in_step_folder_only
    ? `${app.name} can only write in the ticket’s folder.`
    : `${app.name} can run any command on this computer.`;
}

const rank = (access: Access) => ACCESS.findIndex((a) => a.value === access);

/** The access the step's work needs and it does not have yet, if any. */
export function raisedAccess(who: StepWho | undefined): Access | null {
  return who?.kind === "agent" &&
    who.asks_for &&
    rank(who.asks_for) > rank(who.access)
    ? who.asks_for
    : null;
}

const stepAutomationsRead = read({
  key: "step-automations",
  call: () => stepsClient.automations(),
  failure: "load which steps start an Agent",
});

export function useStepAutomations(active = true) {
  return useRead(stepAutomationsRead, null, { active });
}
