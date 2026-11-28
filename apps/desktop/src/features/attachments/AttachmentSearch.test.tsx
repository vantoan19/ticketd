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
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import { bridgeDefault } from "@/test/bridge-defaults";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const home = {
  kind: "ticket",
  id: "ticket-1",
  reference: "T-TR1",
  title: "Daily trace review",
  status: "Todo",
  plan: null,
} as const;

function fileRow(
  id: string,
  displayName: string,
  home: AttachmentBrowseRow["home"],
) {
  return {
    attachment: {
      id,
      display_name: displayName,
      original_filename: `${id}.log`,
      size_bytes: 125,
      kind: "local_snapshot",
      locator: `${id}/bytes/${id}.log`,
    },
    family: "text",
    home,
    used_in: Number(Boolean(home)),
    legacy_drafts_pending: false,
    pdf_pages: null,
    missing: false,
    opened: false,
    last_opened_at: null,
  } satisfies AttachmentBrowseRow;
}

test("Files search shows name matches and matching work with file counts", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "search_files")
      return {
        names: [fileRow("trace", "Live trace.log", null)],
        homes: [
          { source: home, files: [fileRow("before", "before.log", home)] },
          {
            source: { kind: "plan", id: "plan-1", title: "Trace rollout" },
            files: [fileRow("review", "review.log", null)],
          },
        ],
        names_count: 1,
        work_count: 2,
      };
    return bridgeDefault(command);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("button", { name: "Search files" }));
  fireEvent.change(screen.getByRole("searchbox", { name: "Search files" }), {
    target: { value: "trace" },
  });

  const names = await screen.findByRole("heading", { name: "Names 1" });
  const work = screen.getByRole("heading", { name: "In tickets and Plans 2" });
  expect(
    names.compareDocumentPosition(work) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(screen.getByText("3")).toBeTruthy();

  const name = screen.getByRole("button", { name: "Live trace.log" });
  expect(within(name).getByRole("mark").textContent).toBe("trace");
  const ticket = screen.getByRole("button", {
    name: "Daily trace review, 1 file",
  });
  expect(within(ticket).getByRole("mark").textContent).toBe("trace");
  const plan = screen.getByRole("button", { name: "Trace rollout, 1 file" });
  expect(within(plan).getByRole("mark").textContent).toBe("Trace");
  expect(screen.queryByRole("button", { name: "before.log" })).toBeNull();
  fireEvent.keyDown(ticket, { key: "ArrowRight" });
  expect(ticket.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("button", { name: "before.log" })).toBeTruthy();
});
