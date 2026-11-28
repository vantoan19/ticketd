// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import { bridgeDefault } from "@/test/bridge-defaults";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

function addedOn(daysAgo: number) {
  const date = new Date();
  date.setDate(date.getDate() - daysAgo);
  date.setHours(12, 0, 0, 0);
  return date;
}

function file(name: string, date: Date, sameHome = false): AttachmentBrowseRow {
  return {
    attachment: {
      id: name,
      display_name: name,
      original_filename: name,
      locator: name,
      kind: "local_snapshot",
      size_bytes: 10,
      added_at: date.toISOString(),
    },
    family: "pdf",
    home: sameHome
      ? {
          kind: "ticket",
          id: "release",
          reference: "T-RELEASE",
          title: "Release evidence",
          status: "Todo",
          plan: null,
        }
      : null,
    used_in: sameHome ? 1 : 0,
    legacy_drafts_pending: false,
    pdf_pages: null,
    missing: false,
    opened: false,
    last_opened_at: null,
  };
}

test("Recent puts same-day files from one home in a stack under local day headings", async () => {
  const weekday = addedOn(2);
  const older = addedOn(12);
  const rows = [
    ...[1, 2, 3, 4].map((index) =>
      file(`Screenshot ${index}.pdf`, addedOn(0), true),
    ),
    file("Older release evidence.pdf", weekday, true),
    file("Manual.pdf", older),
  ];
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "browse_attachments") return rows;
    if (command === "attachment_home_set")
      return rows.filter(({ home }) => home);
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />);
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const today = await screen.findByRole("list", { name: "Today" });
  expect(screen.getByRole("heading", { name: "Today" })).toBeTruthy();
  const stack = within(today).getByRole("button", {
    name: "Release evidence, 4 files",
  });
  expect(
    within(
      screen.getByRole("list", {
        name: weekday.toLocaleDateString(undefined, { weekday: "long" }),
      }),
    ).getByRole("button", { name: "Older release evidence.pdf" }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Manual.pdf" })).toBeTruthy();
  expect(
    screen.getByRole("heading", {
      name: older.toLocaleDateString(undefined, {
        month: "short",
        day: "numeric",
        ...(older.getFullYear() !== new Date().getFullYear()
          ? { year: "numeric" }
          : {}),
      }),
    }),
  ).toBeTruthy();
  fireEvent.click(stack);
  const tiles = await screen.findByRole("list", {
    name: "Contact sheet files",
  });
  expect(
    within(tiles).getByRole("button", { name: "Older release evidence.pdf" }),
  ).toBeTruthy();
  fireEvent.click(
    within(tiles).getByRole("button", { name: "Screenshot 1.pdf" }),
  );
  expect(stack.getAttribute("aria-expanded")).toBe("true");
  expect(
    within(today).getByRole("button", { name: "Screenshot 1.pdf" }),
  ).toHaveProperty("ariaCurrent", "true");
});

async function filesMenu() {
  const trigger = await screen.findByRole("button", {
    name: "More library actions",
  });
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
  return screen.findByRole("menu");
}

async function choose(name: string, option: string | RegExp) {
  const menu = await filesMenu();
  fireEvent.keyDown(within(menu).getByRole("menuitem", { name }), {
    key: "ArrowRight",
  });
  fireEvent.click(await screen.findByRole("menuitemradio", { name: option }));
}

test("Recent shows a known page count even for a PDF too large for a still", async () => {
  const large = file("Release report.pdf", addedOn(0));
  large.attachment.id = "large-pdf";
  large.attachment.size_bytes = 16 * 1024 * 1024;
  large.pdf_pages = 25;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "browse_attachments") return [large];
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />);
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", {
    name: "Release report.pdf",
    description: /PDF · 25 pages/,
  });
  expect(invoke).not.toHaveBeenCalledWith("attachment_pdf", expect.anything());
});

test("the Files menu requests each Recent sort", async () => {
  const recent = file("Follow-up plan.pdf", addedOn(0));
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "browse_attachments" ? [recent] : bridgeDefault(command),
  );

  render(<AttachmentLibrary />);
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Follow-up plan.pdf" });
  for (const [label, sort] of [
    ["Recently opened", "opened"],
    ["Name", "name"],
    ["Largest first", "largest"],
    ["Recently added", "added"],
  ] as const) {
    await choose("Sort by", label);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("browse_attachments", {
        fileType: "all",
        sort,
        quarantined: false,
        limit: 50,
        offset: 0,
      }),
    );
  }
});

test("the Files menu counts types and clears its one Type chip", async () => {
  const pdf = file("Report.pdf", addedOn(0));
  const archive = { ...file("Archive.zip", addedOn(0)), family: "archive" };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_browse_counts")
      return {
        all: 2,
        pictures: 0,
        pdfs: 1,
        reports: 0,
        text: 0,
        archives: 1,
        video: 0,
        quarantined: 0,
      };
    if (command === "browse_attachments")
      return args && "fileType" in args && args.fileType === "pdfs"
        ? [pdf]
        : [pdf, archive];
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />);
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: "Archive.zip" });
  await choose("Type", /^PDFs\s*1$/);
  const clear = await screen.findByRole("button", {
    name: "Remove filter PDFs",
  });
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Archive.zip" })).toBeNull(),
  );
  expect(screen.getByRole("button", { name: "Report.pdf" })).toBeTruthy();
  fireEvent.click(clear);
  expect(
    await screen.findByRole("button", { name: "Archive.zip" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Remove filter PDFs" }),
  ).toBeNull();
});

test("Quarantine is reachable from the menu even when it holds the only file", async () => {
  const archived = file("Quarantined.pdf", addedOn(0));
  archived.attachment.quarantined = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_browse_counts")
      return {
        all: 0,
        pictures: 0,
        pdfs: 0,
        reports: 0,
        text: 0,
        archives: 0,
        video: 0,
        quarantined: 1,
      };
    if (
      command === "browse_attachments" &&
      args &&
      "quarantined" in args &&
      args.quarantined
    )
      return [archived];
    return bridgeDefault(command);
  });

  render(<AttachmentLibrary />);
  await screen.findByText("No files yet");
  const menu = await filesMenu();
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: /^Quarantine\s*1$/ }),
  );
  expect(
    await screen.findByRole("button", { name: "Quarantined.pdf" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Back to Files" }));
  expect(await screen.findByText("No files yet")).toBeTruthy();
});
