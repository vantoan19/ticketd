// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  within,
} from "@testing-library/react";
import type { ReactElement } from "react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { PlanEvidence } from "@/features/plans/record/PlanEvidence";
import { evidencePageSchema } from "@/lib/api/client-evidence-schemas";
import { TestReads } from "@/lib/workspace-reads/testing";
import { OpenEvidence } from "./evidence-test-support";

const render = (ui: ReactElement) => rtlRender(ui, { wrapper: TestReads });

function item(name: string, value: string, prior?: string) {
  return {
    id: name,
    name,
    kind: "verification",
    value,
    created_at: "2026-12-01T00:00:00Z",
    updated_at: "2026-12-02T00:00:00Z",
    editing_agent: "codex",
    versions: prior
      ? [
          {
            id: prior,
            name,
            kind: "verification",
            value: prior,
            updated_at: "2026-12-01T00:00:00Z",
            editing_agent: "claude-code",
          },
        ]
      : [],
  };
}

const items = [
  item("Core checks", "Core passed", "Core failed"),
  item("Desktop checks", "Desktop passed", "Desktop failed"),
  item("CLI checks", "CLI passed"),
];
const page = { items, total: items.length };

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string) =>
    command === "ticket_evidence_page" ? page : undefined,
  ),
}));

afterEach(cleanup);

test.each(["ticket", "Plan"])(
  "opens one evidence timeline at a time on a %s",
  async (owner) => {
    render(
      owner === "ticket" ? (
        <OpenEvidence reference="T-1" />
      ) : (
        <PlanEvidence
          planId="plan"
          evidence={evidencePageSchema.parse(page)}
          folded={false}
          addRequest={0}
          onChanged={() => {}}
        />
      ),
    );
    const [core, desktop] = await screen.findAllByRole("button", {
      name: "2 versions",
    });
    if (!core || !desktop) throw new Error("Expected two versioned rows");
    expect(screen.queryByText("Core failed")).toBeNull();
    expect(core.getAttribute("aria-expanded")).toBe("false");
    core.focus();
    await userEvent.keyboard("{Enter}");
    expect(document.activeElement).toBe(core);
    expect(core.getAttribute("aria-expanded")).toBe("true");
    const history = document.getElementById(
      core.getAttribute("aria-controls") ?? "",
    );
    if (!history) throw new Error("Expected inline evidence history");
    expect(within(history).getByText("Current")).toBeTruthy();
    expect(within(history).getByText("Core failed")).toBeTruthy();
    fireEvent.click(desktop);
    expect(core.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Core failed")).toBeNull();
    expect(screen.getByText("Desktop failed")).toBeTruthy();
    fireEvent.click(desktop);
    expect(screen.queryByText("Desktop failed")).toBeNull();
  },
);
