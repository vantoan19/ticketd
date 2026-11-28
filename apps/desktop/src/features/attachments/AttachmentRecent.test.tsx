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
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "browse_attachments" ? rows : bridgeDefault(command),
  );

  render(<AttachmentLibrary />);
  fireEvent.click(screen.getByRole("radio", { name: "Recent" }));
  const today = await screen.findByRole("list", { name: "Today" });
  expect(screen.getByRole("heading", { name: "Today" })).toBeTruthy();
  expect(
    within(today).getByRole("button", { name: "Release evidence, 4 files" }),
  ).toBeTruthy();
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
