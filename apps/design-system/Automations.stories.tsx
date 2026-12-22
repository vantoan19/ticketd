import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { useLayoutEffect } from "react";
import { expect, within } from "storybook/test";
import { AutomationsView } from "@/features/automations/AutomationsView";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import "@/features/plans/plan.css";
import fixture from "./automation-run-fixture.json";

const { agent, completed } = fixture;
const history = Array.from({ length: 24 }, (_, offset) => {
  const index = offset + 1;
  const id = "earlier-" + index;
  const dayOffset = (index <= 3 ? 4 - index : 3 - index) * 86_400_000;
  const moved = (time: string) =>
    new Date(Date.parse(time) + dayOffset).toISOString();
  return {
    ...completed,
    id,
    ticket: {
      id,
      reference: "T-HL" + (index + 1),
      title: "Payment retry " + index,
    },
    created_at: moved(completed.created_at),
    started_at: moved(completed.started_at),
    ended_at: moved(completed.ended_at),
    steps: completed.steps.map((step) => ({
      ...step,
      started_at: moved(step.started_at),
      ended_at: moved(step.ended_at),
    })),
  };
});
const runs = [...history.slice(0, 3), completed, ...history.slice(3)];

function AutomationRuns() {
  useLayoutEffect(() => {
    mockIPC((command, payload) => {
      switch (command) {
        case "automation_list":
        case "chat_harnesses":
        case "list_sources":
          return [];
        case "get_github_readiness":
        case "get_github_repositories":
          return bridgeDefault(command);
        case "automation_agent_list":
          return [agent];
        case "automation_run_list_all":
          return runs;
        case "automation_run_get": {
          const id = payload && "id" in payload ? payload.id : undefined;
          const run = runs.find((entry) => entry.id === id);
          if (run) return run;
          throw new Error("This run is unavailable in the example.");
        }
        default:
          throw new Error("Only run inspection is available in this example.");
      }
    });
    return () => clearMocks();
  }, []);
  return (
    <TestReads>
      <div className="relative flex h-dvh flex-col bg-surface">
        <AutomationsView />
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Automations",
  component: AutomationRuns,
  tags: ["autodocs"],
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "600px" },
      description: {
        component: [
          "In Runs, open the completed run on T-HL1. The Release tester step failed, and the run completed via its failure path. Use Up and Down in the execution timeline and Enter to inspect a step. Escape returns to the opener. Back to runs restores the same row. At narrow widths the run replaces its list.",
          "This preview uses the desktop Automations screen with a read-only synthetic history from A24. Use the App checks for sidebar navigation, the editor, and taking over an agent's Chat.",
          "[Automations screen](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/automations/AutomationsView.tsx) · [Run presentation](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/automations/RunView.tsx) · [Editor and branches (A23)](ticketd://ticket/T-UB907) · [App run and Chat takeover (A24)](ticketd://ticket/T-UB908)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof AutomationRuns>;
export default meta;

export const InspectCompletedRun: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-automations",
    "intent-inspect-automation-run",
    "intent-return-to-run-list",
    "source:apps/desktop/src/features/automations/AutomationsView.tsx",
    "check:apps/design-system/Automations.test.tsx",
    "check:apps/desktop/src/features/automations/AutomationsView.test.tsx",
    "check:apps/desktop/src/features/automations/RunView.test.tsx",
  ],
  play: async ({ canvas, canvasElement, userEvent }) => {
    const list = canvas.getByRole("region", { name: "Automation list" });
    const trigger = within(list).getByRole("button", { name: "Automations" });
    trigger.focus();
    await userEvent.keyboard("{Enter}");
    const runs = await within(canvasElement.ownerDocument.body).findByRole(
      "menuitemradio",
      { name: "Runs" },
    );
    runs.focus();
    await userEvent.keyboard("{Enter}");
    const runList = await canvas.findByRole("region", { name: "Run list" });
    await expect(
      await within(runList).findByRole("button", {
        name: /T-HL1\b.*Completed/,
      }),
    ).toBeVisible();
  },
};
