// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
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

test("what was decided about a group is dropped when its Files change", async () => {
  const user = userEvent.setup();
  let files = olderFiles();
  const confirmed: { title: string; steps: unknown[] }[][] = [];
  mockIPC((command, args) => {
    if (command === "artifact_older_files") return files;
    if (command !== "group_older_files") return undefined;
    confirmed.push(
      (args as { choices: { title: string; steps: unknown[] }[] }).choices,
    );
    // Another revision arrived meanwhile, so the next read proposes it too.
    const [group] = olderFiles().groups;
    files = {
      ...files,
      groups: [
        {
          ...group!,
          steps: [
            ...group!.steps,
            {
              filename: "checkout-v3.html",
              member: { ...group!.steps[1]!.member, revision_id: "newer" },
            },
          ],
        },
      ],
    };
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
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <OlderDialog onClose={() => {}} onOpen={() => {}} />
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Change title and type" }),
  );
  const title = await screen.findByRole("textbox");
  await user.clear(title);
  await user.type(title, "Mine");
  await user.click(screen.getByRole("button", { name: "Preview 2 files" }));
  await user.click(screen.getByRole("button", { name: "Confirm grouping" }));
  await screen.findByRole("button", { name: "Review again" });
  act(() => signal.change());
  await user.click(screen.getByRole("button", { name: "Review again" }));
  await user.click(
    await screen.findByRole("button", { name: "Preview 3 files" }),
  );
  await user.click(screen.getByRole("button", { name: "Confirm grouping" }));
  await vi.waitFor(() => expect(confirmed).toHaveLength(2));
  expect(confirmed[0]?.[0]?.steps).toHaveLength(2);
  expect(confirmed[1]?.[0]?.steps).toHaveLength(3);
});
