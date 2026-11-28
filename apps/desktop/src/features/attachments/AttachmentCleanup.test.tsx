// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { AttachmentCleanupReview } from "@/lib/api/attachments";
import { AttachmentCleanup } from "./AttachmentCleanup";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

function review(id: string, eligible: boolean): AttachmentCleanupReview {
  return {
    attachment: {
      id,
      display_name: `${id}.txt`,
      original_filename: `${id}.txt`,
      size_bytes: 32,
      kind: "local_snapshot",
      locator: `${id}/bytes/${id}.txt`,
    },
    eligible,
    reason: eligible ? "Unused local snapshot" : "Protected by a draft",
    usage: {
      eligible,
      legacy_drafts_pending: false,
      protections: eligible
        ? []
        : [{ kind: "draft", owner: "draft", ticket_id: null, trashed: false }],
    },
  };
}

function openCleanup(lastPage: AttachmentCleanupReview[]) {
  const firstPage = Array.from({ length: 50 }, (_, index) =>
    review(`draft-${index + 1}`, false),
  );
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command !== "attachment_cleanup_reviews")
      throw new Error(`Unexpected ${command}`);
    return args && "offset" in args && args.offset === 0 ? firstPage : lastPage;
  });
  render(<AttachmentCleanup onClose={vi.fn()} onChanged={vi.fn()} />);
}

test("a protected first page leaves later unused files discoverable", async () => {
  openCleanup([review("unused", true)]);
  const more = await screen.findByRole("button", {
    name: "Show 50 more files",
  });
  expect(screen.queryByText("No unused files.")).toBeNull();
  expect(
    screen.queryByRole("checkbox", { name: "Select all unused files" }),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: /^Protected\s*50$/ }));
  const protectedFile = screen.getByRole("checkbox", {
    name: "Select draft-1.txt",
  });
  expect(protectedFile).toHaveProperty("disabled", true);
  const protectedFiles = screen.getByRole("list", { name: "Protected files" });
  expect(
    within(protectedFiles).getAllByText("In an unsaved draft"),
  ).toHaveLength(50);

  fireEvent.click(more);
  const unusedFile = await screen.findByRole("checkbox", {
    name: "Select unused.txt",
  });
  expect(unusedFile).toHaveProperty("disabled", false);
  fireEvent.click(
    screen.getByRole("checkbox", { name: "Select all unused files" }),
  );
  expect(unusedFile).toHaveProperty("checked", true);
  expect(
    screen.getByRole("button", { name: "Move to quarantine" }),
  ).toHaveProperty("disabled", false);
});

test("cleanup shows its empty state after the last page has no unused files", async () => {
  openCleanup([review("older-draft", false)]);
  fireEvent.click(
    await screen.findByRole("button", { name: "Show 50 more files" }),
  );

  expect(await screen.findByText("No unused files.")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Show 50 more files" }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: /^Protected\s*51$/ })).toBeTruthy();
});
