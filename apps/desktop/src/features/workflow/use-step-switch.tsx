/**
 * Switching steps on and off for this computer, the same from their panel, the
 * graph, Settings and the Automations page. A step whose work needs more access
 * than it has is asked about first.
 */
import { useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { stepsClient } from "@/lib/api/steps";
import { ticketTypesClient } from "@/lib/api/ticket-types";
import type { Agent } from "@/features/agents/client";
import { agentsRead } from "@/features/agents/reads-boot";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useRead, useWrote } from "@/lib/workspace-reads";
import {
  fillWorkflowSetup,
  useWorkflowSetup,
} from "@/lib/workspace-reads/workflow-setup";
import { commandReach, raisedAccess, type AgentWho } from "./step-starts";
import { SwitchOnQuestion, type Raise } from "./SwitchOnQuestion";

type Step = { step_id: string; workflow_id: string };
type Pending = { steps: Step[]; raises: Raise[] };

export function useStepSwitch() {
  const setup = useWorkflowSetup().value;
  const agents: Agent[] = useRead(agentsRead, null).value ?? [];
  const catalog = useHarnessCatalog();
  const wrote = useWrote();
  const { show } = useStatusLine();
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);

  const stepOf = ({ step_id, workflow_id }: Step) =>
    setup?.workflows
      .find(({ id }) => id === workflow_id)
      ?.steps.find(({ id }) => id === step_id);

  async function write(doing: string, run: () => Promise<void>) {
    setBusy(true);
    try {
      await run();
      setPending(null);
      await wrote();
    } catch (reason) {
      const failure = describeFailure(reason, doing);
      show({ tone: "error", message: `${failure.title}. ${failure.sentence}` });
    } finally {
      setBusy(false);
    }
  }

  /** `ask`: name who gets which access also where none of it is new. */
  function set(steps: Step[], on: boolean, { ask = false } = {}) {
    const raises = on
      ? steps.flatMap((item) => {
          const step = stepOf(item);
          if (step?.who?.kind !== "agent") return [];
          const raised = raisedAccess(step.who);
          if (!raised && !ask) return [];
          const access = raised ?? step.who.access;
          const { agent: agentId } = step.who;
          const agent = agents.find(({ id }) => id === agentId);
          const app = catalog.find(({ id }) => id === agent?.runs_with.harness);
          return [
            {
              step: step.name,
              agent: agent?.name ?? "The Agent",
              access,
              reach: commandReach(app, access),
            },
          ];
        })
      : [];
    if (raises.length) {
      setPending({ steps, raises });
      return;
    }
    void write(on ? "switch the step on" : "switch the step off", () =>
      stepsClient.switch(
        steps.map(({ step_id }) => step_id),
        on,
      ),
    );
  }

  /** The access is a change of the step, which switches it on here as well. */
  function allow({ steps }: Pending) {
    void write("switch the step on", async () => {
      const changes = steps.flatMap((item) => {
        const step = stepOf(item);
        const access = raisedAccess(step?.who);
        return step && access
          ? [
              {
                kind: "save_step" as const,
                workflow: item.workflow_id,
                id: item.step_id,
                entries: { who: { ...(step.who as AgentWho), access } },
              },
            ]
          : [];
      });
      // Steps that already have their access change nothing in the workflow.
      if (changes.length) {
        const answer = await ticketTypesClient.changeSetup(
          crypto.randomUUID(),
          { changes },
        );
        if (answer.kind === "review")
          throw new Error("Open the workflow to apply this change.");
        void wrote({ fills: [fillWorkflowSetup(answer.setup)] });
      }
      const raised = new Set(changes.map(({ id }) => id));
      const rest = steps.filter(({ step_id }) => !raised.has(step_id));
      if (rest.length)
        await stepsClient.switch(
          rest.map(({ step_id }) => step_id),
          true,
        );
    });
  }

  return {
    busy,
    set,
    question: pending && (
      <SwitchOnQuestion
        raises={pending.raises}
        busy={busy}
        onCancel={() => setPending(null)}
        onAllow={() => allow(pending)}
      />
    ),
  };
}
