// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArchivedStrip } from "./ArchivedStrip";
import { artifactView } from "./test-fixtures";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("a Restore that fails keeps the strip and Retry restores", async () => {
  const user = userEvent.setup();
  let busy = true;
  mockIPC((command) => {
    if (command !== "set_artifact_archived") return undefined;
    if (busy) {
      busy = false;
      // eslint-disable-next-line @typescript-eslint/only-throw-error -- the bridge rejects with a plain object
      throw { code: "workspace_busy", message: "The Workspace is busy." };
    }
    return { ...artifactView, archived: false };
  });
  const onRestored = vi.fn();
  render(<ArchivedStrip view={artifactView} onRestored={onRestored} />, {
    wrapper: TestReads,
  });
  await user.click(screen.getByRole("button", { name: "Restore" }));
  await user.click(await screen.findByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(onRestored).toHaveBeenCalledOnce());
});
