/** What starts at a status: the reads, and what adds and switches one. */
import { useStatusLine } from "@/components/ui/use-status-line";
import { agentAutomationsRead, agentsRead } from "@/features/agents/reads";
import {
  automationsClient,
  type Automation,
  type AutomationStep,
  type AutomationTrigger,
} from "@/features/automations/client";
import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import { skip } from "@/lib/workspace-reads";
import { useRead } from "@/lib/workspace-reads/use-read";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import type { Place } from "./starts-at";

export type Agent = { id: string; name: string; avatar: string };
export type Does =
  | { kind: "run_agent"; agent: Agent }
  | { kind: "notify" }
  | { kind: "change_ticket" };

export const WORDS = {
  run_agent: { icon: "Bot", label: "Run agent" },
  notify: { icon: "Bell", label: "Notify me" },
  change_ticket: { icon: "SquarePen", label: "Change ticket" },
} as const;

const EMPTY_AUTOMATIONS: readonly Automation[] = [];
const EMPTY_AGENTS: readonly Agent[] = [];

export function useStarts(enabled = true) {
  return {
    automations:
      useRead(agentAutomationsRead, enabled ? null : skip).value ??
      EMPTY_AUTOMATIONS,
    agents: useRead(agentsRead, enabled ? null : skip).value ?? EMPTY_AGENTS,
  };
}

/** Makes one, off, with its trigger filled in; and switches them on and off. */
export function useStartActions(place: { projectId: string | null }) {
  const line = useStatusLine();
  const wrote = useWrote();
  const fail = (reason: unknown) =>
    line.show({
      tone: "error",
      message: toFailure(reason).message,
      details: describeFailure(reason, "change the Automation").details,
    });

  async function add(at: Place, does: Does) {
    if (!at.id && place.projectId === null) return;
    const trigger: AutomationTrigger = {
      kind: "status_changed",
      to: at.kind,
      from: null,
      ...(at.id && { to_project_status: at.id }),
    };
    const id = crypto.randomUUID();
    const step: AutomationStep =
      does.kind === "run_agent"
        ? {
            id,
            kind: does.kind,
            agent_id: does.agent.id,
            execution_folder: null,
          }
        : does.kind === "notify"
          ? {
              id,
              kind: does.kind,
              text: "{{ticket.reference}} {{ticket.title}}",
              opens: "ticket",
            }
          : { id, kind: does.kind, change: null };
    try {
      const made = await automationsClient.createAutomation();
      try {
        await automationsClient.updateAutomation(
          made.id,
          {
            name:
              does.kind === "run_agent"
                ? `Run ${does.agent.name}`
                : WORDS[does.kind].label,
            trigger,
            // An exact status ID already determines scope. A kind here is Project-specific.
            conditions:
              at.id || place.projectId === null
                ? []
                : [{ kind: "project", any_of: [place.projectId] }],
            steps: [step],
          },
          false,
        );
      } catch (reason) {
        await automationsClient.deleteAutomation(made.id);
        throw reason;
      }
    } catch (reason) {
      fail(reason);
    }
    await wrote();
  }

  async function setOn(automation: Automation, on: boolean) {
    try {
      await automationsClient.setAutomationEnabled(automation.id, on);
    } catch (reason) {
      fail(reason);
    }
    await wrote();
  }

  return { add, setOn };
}
