// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { OlderDialog } from "./OlderDialog";
import { olderFiles } from "./test-fixtures";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("nothing is written before the preview is confirmed, and refusals say why", async () => {
  const user = userEvent.setup();
  const writes: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "artifact_older_files") return olderFiles();
    if (command !== "group_older_files") return undefined;
    writes.push(args);
    return {
      grouping_id: null,
      groups: [
        {
          proposal_id: "group-1",
          title: "Checkout study",
          status: "refused",
          artifact_id: null,
          current_version_id: null,
          reason: "a File changed since the preview",
        },
      ],
    };
  });
  render(<OlderDialog onClose={() => {}} onOpen={() => {}} />, {
    wrapper: TestReads,
  });

  await user.click(
    await screen.findByRole("button", { name: "Preview 2 files" }),
  );
  expect(writes).toHaveLength(0);
  await user.click(screen.getByRole("button", { name: "Confirm grouping" }));
  await vi.waitFor(() => expect(writes).toHaveLength(1));
  expect((await screen.findByRole("alert")).textContent).toContain(
    "a File changed since the preview",
  );
});
