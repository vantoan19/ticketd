import { expect, test, vi } from "vitest";
import { client } from "./client";
import { projectStatusesClient } from "./project-statuses";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

test("Workspace columns and Workflow counts load without a Project", async () => {
  const doing = {
    id: "doing",
    name: "Doing",
    kind: "In progress",
    color: "orange",
    default: true,
  };
  const workflow = { own: true, statuses: [{ ...doing, tickets: 5 }] };
  invoke.mockImplementation(async (command: string) => {
    if (command === "workspace_status_columns") return [doing];
    if (command === "workspace_statuses") return workflow;
    throw new Error(command);
  });
  await expect(client.workspaceStatusColumns()).resolves.toEqual([doing]);
  await expect(projectStatusesClient.workspaceStatuses()).resolves.toEqual(
    workflow,
  );
  invoke.mockResolvedValueOnce([{ ...doing, kind: "unknown" }]);
  await expect(client.workspaceStatusColumns()).rejects.toThrow();
});
