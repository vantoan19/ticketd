// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { workspaceUpgradeClient } from "./workspace-upgrade";

afterEach(clearMocks);

test("the state command's answer is validated, and a failure becomes a BridgeFailure", async () => {
  let answer: unknown = { revision: 2, state: "preparing_backup" };
  mockIPC((command) => {
    if (command === "workspace_upgrade_state") return answer;
    throw new Error(`Unexpected command ${command}`);
  });
  expect(await workspaceUpgradeClient.state()).toEqual({
    revision: 2,
    state: "preparing_backup",
  });

  answer = { revision: 3, state: "backing_up", percent: 42 };
  expect(await workspaceUpgradeClient.state()).toEqual({
    revision: 3,
    state: "backing_up",
    percent: 42,
  });

  answer = {
    revision: 5,
    state: "failed",
    failure: { code: "disk_full", message: "no space" },
    backup_path: null,
  };
  const failed = await workspaceUpgradeClient.state();
  if (failed.state !== "failed") throw new Error("expected failed");
  expect(failed.failure.kind).toBe("disk_full");
  expect(failed.backup_path).toBeNull();

  answer = { revision: 6, state: "backing_up", percent: 150 };
  await expect(workspaceUpgradeClient.state()).rejects.toThrow();
});
