// @vitest-environment jsdom
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { setPreference } from "@/lib/preferences";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string) => path,
}));

vi.mock("./pdf-document", () => ({ openPdf: vi.fn() }));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  setPreference("attachmentDetails", false);
  vi.resetAllMocks();
});

test("File Details edits a saved missing file and reflects later Workspace tag edits", async () => {
  const file = {
    id: "report",
    display_name: "Release notes.txt",
    original_filename: "Release notes.txt",
    kind: "local_snapshot",
    size_bytes: 16,
    added_at: "2026-11-28T09:00:00.000Z",
    locator: "report/bytes/notes.txt",
  };
  const vocabulary = {
    groups: [{ id: "kind", name: "File kind", scope: ["files"] }],
    tags: [
      { id: "recording", name: "recording", group_id: "kind", color: "purple" },
      {
        id: "review",
        name: "review",
        group_id: null,
        color: "green",
        icon: { kind: "builtin", glyph: "pen_tool" },
      },
    ],
    read_only: false,
  };
  let names: string[] = [];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case "current_work_attachments":
        return {
          groups: [
            {
              plan: null,
              files: [
                {
                  attachment: file,
                  tags: names,
                  family: "text",
                  pdf_pages: null,
                  home: null,
                  used_in: 0,
                  legacy_drafts_pending: false,
                  opened: true,
                  last_opened_at: null,
                },
              ],
            },
          ],
          current: 1,
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      case "attachment_availability":
        return [{ id: file.id, state: "downloaded", progress: null }];
      case "attachment_home_set":
        return [];
      case "missing_attachments":
        return [file.id];
      case "attachment_workspace_id":
        return "workspace";
      case "record_attachment_open":
        return "2026-11-28T09:00:00.000Z";
      case "attachment_preview":
        return {
          attachment: file,
          status: "missing",
          media_type: null,
          can_open: false,
          message: null,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      case "ticket_tag_vocabulary":
        return vocabulary;
      case "attachment_tags":
        expect(args).toEqual({ id: file.id });
        return names;
      case "set_attachment_tag_group_value":
        expect(args).toEqual({
          id: file.id,
          groupId: "kind",
          expectedTagId: null,
          nextTagId: "recording",
        });
        names = ["recording"];
        return names;
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });

  setPreference("attachmentDetails", false);
  const signal = fakeChangeSignal();
  const user = userEvent.setup();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: file.display_name });
  expect(invoke).not.toHaveBeenCalledWith("attachment_tags", expect.anything());
  await user.click(row);
  await screen.findByText("Missing from this computer");
  await user.keyboard("i");
  const details = screen.getByRole("complementary", { name: "Details" });
  await user.click(
    await within(details).findByRole("button", { name: "Add tags" }),
  );
  const picker = await screen.findByRole("dialog", { name: /tags/i });
  await user.click(await within(picker).findByText("recording"));
  expect(await within(details).findByText("recording")).toBeTruthy();

  await user.keyboard("{Escape}");
  const edit = within(details).getByRole("button", { name: "Edit tags" });
  expect(document.activeElement).toBe(edit);
  await user.keyboard("i");
  expect(screen.getByRole("complementary", { name: "Details" })).toBe(details);
  expect(document.activeElement).toBe(edit);
  expect(screen.getByRole("region", { name: file.display_name })).toBeTruthy();

  names = ["review", "qa", "beta", "reference"];
  await act(async () => signal.change());
  expect(await within(details).findByText("review")).toBeTruthy();
  expect(within(details).queryByText("recording")).toBeNull();

  row.focus();
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement?.tagName).toBe("TIME");
  await user.keyboard("{ArrowRight}");
  const icon = await screen.findByRole("button", { name: "review" });
  expect(document.activeElement).toBe(icon);
  await user.keyboard("{ArrowRight}");
  const more = screen.getByRole("button", { name: /more tag/ });
  expect(document.activeElement).toBe(more);
  expect(more.tabIndex).toBe(-1);
  const overflow = await screen.findByRole("dialog", { name: "More tags" });
  expect(within(overflow).getByText("reference")).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "More tags" })).toBeNull();
  expect(document.activeElement).toBe(more);
  expect(screen.getByRole("region", { name: file.display_name })).toBeTruthy();
});
