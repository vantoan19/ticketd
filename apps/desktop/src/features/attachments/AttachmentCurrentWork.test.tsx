// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { bridgeDefault } from "@/test/bridge-defaults";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  localStorage.clear();
});

const plan = { id: "release-plan", name: "Release", archived: false };
const home = {
  kind: "ticket",
  id: "review-ticket",
  reference: "T-REVIEW",
  title: "Review the release",
  status: "In review",
  plan,
};
function row(name: string, id = name) {
  return {
    attachment: {
      id,
      display_name: name,
      original_filename: "trace.log",
      size_bytes: 4,
      kind: "local_snapshot",
      locator: `${id}/bytes/trace.log`,
    },
    home,
    used_in: 1,
    legacy_drafts_pending: false,
  };
}

test("Files opens on Current work, remembers group folds, and switches to Recent", async () => {
  const planned = row("Release trace");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "current_work_attachments") {
      return {
        current: 2,
        groups: [
          { plan, files: [planned] },
          { plan: null, files: [row("Open work trace")] },
        ],
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    }
    if (command === "search_attachments") {
      return [
        {
          attachment: row("Most recent trace").attachment,
          usage: {
            eligible: true,
            legacy_drafts_pending: false,
            protections: [],
          },
          related: false,
        },
      ];
    }
    return bridgeDefault(command);
  });
  const view = render(<AttachmentLibrary />);
  expect(
    await screen.findByRole("radio", { name: /Current work\s*2/ }),
  ).toHaveProperty("ariaChecked", "true");
  const release = screen.getByRole("button", { name: /Release\s*1/ });
  expect(release.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("button", { name: /Open tickets\s*1/ })).toBeTruthy();
  const file = screen.getByRole("button", { name: "Release trace" });
  expect(file.tabIndex).toBe(-1);
  expect(release.tabIndex).toBe(0);
  release.focus();
  fireEvent.keyDown(release, { key: "ArrowDown" });
  expect(document.activeElement).toBe(file);
  fireEvent.keyDown(file, { key: "k" });
  expect(document.activeElement).toBe(release);
  fireEvent.keyDown(release, { key: "ArrowLeft" });
  expect(release.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("button", { name: "Release trace" })).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith(
    "search_attachments",
    expect.anything(),
  );
  view.unmount();

  render(<AttachmentLibrary />);
  expect(
    (await screen.findByRole("button", { name: /Release\s*1/ })).getAttribute(
      "aria-expanded",
    ),
  ).toBe("false");
  expect(screen.queryByRole("button", { name: "Release trace" })).toBeNull();
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  expect(
    await screen.findByRole("button", { name: "Most recent trace" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: /Current work\s*2/ }));
  expect(screen.getByRole("button", { name: "Open work trace" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Most recent trace" }),
  ).toBeNull();
});

test("Finished work and Unused load on opening, page in, and offer Clean up", async () => {
  const finished = Array.from({ length: 51 }, (_, i) =>
    row(`Finished file ${i + 1}`),
  );
  const unused = Array.from({ length: 51 }, (_, i) => ({
    ...row(`Unused file ${i + 1}`),
    home: null,
    used_in: 0,
  }));
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "current_work_attachments")
      return {
        current: 0,
        groups: [],
        finished: finished.length,
        unused: unused.length,
        unused_size_bytes: 204,
      };
    if (
      command === "finished_attachments" ||
      command === "unused_attachments"
    ) {
      const records = command === "finished_attachments" ? finished : unused;
      const offset = Number((args as { offset?: number })?.offset);
      return records.slice(offset, offset + 50);
    }
    if (command === "attachment_cleanup_reviews") return [];
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />);
  const finishedFold = await screen.findByRole("button", {
    name: /Finished work\s*51/,
  });
  const unusedFold = screen.getByRole("button", {
    name: /Unused · 204 B\s*51/,
  });
  expect(finishedFold.getAttribute("aria-expanded")).toBe("false");
  expect(unusedFold.getAttribute("aria-expanded")).toBe("false");
  expect(invoke).not.toHaveBeenCalledWith(
    "finished_attachments",
    expect.anything(),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "unused_attachments",
    expect.anything(),
  );

  fireEvent.click(finishedFold);
  expect(
    await screen.findByRole("button", { name: "Finished file 1" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Show 1 more/ }));
  expect(
    await screen.findByRole("button", { name: "Finished file 51" }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("finished_attachments", {
    limit: 50,
    offset: 50,
  });
  fireEvent.click(finishedFold);

  fireEvent.click(unusedFold);
  expect(
    await screen.findByRole("button", { name: "Unused file 1" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Show 1 more/ }));
  expect(
    await screen.findByRole("button", { name: "Unused file 51" }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("unused_attachments", {
    limit: 50,
    offset: 50,
  });
  fireEvent.click(screen.getByRole("button", { name: "Clean up…" }));
  expect(
    await screen.findByRole("dialog", { name: "Clean up unused files" }),
  ).toBeTruthy();
  const list = screen.getByRole("region", { name: "Files" });
  expect(within(list).queryByText(/Drop files anywhere/)).toBeNull();
});
