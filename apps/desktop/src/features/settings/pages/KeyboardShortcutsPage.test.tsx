// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { defaultQuickCaptureClient } from "@/features/quick-capture/client";
import { deferred } from "@/lib/workspace-reads/test-support";
import { workspaceGraphEnabled } from "@/lib/feature-availability";
import { SHORTCUTS, type Shortcut } from "@/lib/shortcuts-catalog";
import { shortcut, shortcutLabel } from "@/lib/shortcuts";
import { isMacPlatform } from "@/lib/platform";
import { KeyboardShortcutsPage } from "@/features/settings/pages/KeyboardShortcutsPage";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  cleanup();
});

const filter = () =>
  screen.getByRole("searchbox", { name: "Filter shortcuts" });
const groupNames = () =>
  screen
    .getAllByRole("heading", { level: 2 })
    .map((heading) => heading.textContent);
test("every real shortcut is listed under its scope", () => {
  render(<KeyboardShortcutsPage />);
  expect(groupNames()).toEqual([
    "Everywhere",
    "Lists",
    "Ticket",
    "Plans",
    "Graphs",
    "Whiteboards",
    "Chat",
    "Dialogs and menus",
  ]);
  for (const shortcut of SHORTCUTS.filter(
    (item) => item.scope !== "Not listed",
  )) {
    const scope = screen.getByRole("region", { name: shortcut.scope });
    expect(within(scope).getByText(shortcut.label)).toBeTruthy();
  }
  expect(screen.getByText("Focus the divider first.")).toBeTruthy();
});

test("Settings lists Workspace graph shortcuts when the page is enabled", () => {
  render(<KeyboardShortcutsPage />);
  for (const label of [
    "Filter the Workspace graph",
    "Switch Workspace graph between Graph and List",
    "Open the Plan’s full graph",
  ]) {
    expect(screen.queryAllByText(label)).toHaveLength(
      workspaceGraphEnabled ? 1 : 0,
    );
  }
});

test("a shared condition is said once, in its group's caption", () => {
  render(<KeyboardShortcutsPage />);
  const everywhere = screen.getByRole("region", { name: "Everywhere" });
  expect(
    within(everywhere).getByText(
      "Letter keys pause while you type or while a dialog or menu is open.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "On the open ticket, or the focused one in a list or board.",
    ),
  ).toBeTruthy();
  // The sentence each row used to repeat is gone from the rows.
  expect(screen.queryByText(/Not while typing or with a dialog/)).toBeNull();
  expect(
    screen.queryByText(/On the focused ticket in a list or board/),
  ).toBeNull();
  // A note that adds something stays.
  expect(
    screen.getByText("In the rich editor, this inserts a link."),
  ).toBeTruthy();
  expect(screen.getByText("While Settings is open.")).toBeTruthy();
  expect(screen.getByText("In the update composer.")).toBeTruthy();
});

test("the Lists shortcuts name the Files view", () => {
  render(<KeyboardShortcutsPage />);
  const lists = screen.getByRole("region", { name: "Lists" });
  expect(within(lists).getByText("Move between files")).toBeTruthy();
  expect(within(lists).getByText("Back to Files")).toBeTruthy();
  expect(
    within(lists).getByText(/In ticket lists and boards, the Inbox, Files/),
  ).toBeTruthy();
});

test("Files lists the HTML Find shortcut and keeps slash for text Find", () => {
  render(<KeyboardShortcutsPage />);
  const modifier = isMacPlatform() ? "Command" : "Control";
  fireEvent.change(filter(), { target: { value: "Find in an HTML preview" } });
  expect(screen.getByRole("img", { name: `${modifier} plus F` })).toBeTruthy();
  fireEvent.change(filter(), {
    target: { value: "Find in a log or text file" },
  });
  expect(
    screen.getByRole("img", { name: `${modifier} plus F or /` }),
  ).toBeTruthy();
});

test("the First run group is gone, and so are its two guide keys", () => {
  render(<KeyboardShortcutsPage />);
  expect(screen.queryByRole("region", { name: "First run" })).toBeNull();
  expect(screen.queryByText("Open Agent skills")).toBeNull();
  expect(screen.queryByText("Open Workspace sync")).toBeNull();
  expect(
    screen.queryByText(/While the guide button or its palette command/),
  ).toBeNull();
  // The guide's tooltip and the palette's chip still read them.
  expect(shortcutLabel("go-sync")).not.toBe("");
  expect(shortcutLabel("go-agent-skills")).not.toBe("");
});

test("Zoom in shows one binding and speaks all three", () => {
  render(<KeyboardShortcutsPage />);
  const mac = isMacPlatform();
  const modifier = mac ? "Command" : "Control";
  const row = screen.getByText("Zoom in").closest("li") ?? document.body;
  const keys = within(row as HTMLElement).getByRole("img", {
    name:
      `${modifier} plus =` +
      ` or ${modifier} plus + or ${modifier} plus Shift plus +`,
  });
  expect(
    Array.from(keys.querySelectorAll("kbd")).map((key) => key.textContent),
  ).toEqual(mac ? ["⌘", "+"] : ["Ctrl", "+"]);
  expect(shortcut("page-zoom-in").keys).toHaveLength(3);
});

test("keys use platform glyphs and are read as words", () => {
  render(<KeyboardShortcutsPage />);
  const mac = isMacPlatform();
  const spokenModifier = mac ? "Command" : "Control";
  const capture = screen.getByRole("img", {
    name: `${spokenModifier} plus Shift plus N`,
  });
  expect(
    Array.from(capture.querySelectorAll("kbd")).map((key) => key.textContent),
  ).toEqual(mac ? ["⌘", "⇧", "N"] : ["Ctrl", "Shift", "N"]);
  expect(
    screen.getAllByRole("img", { name: "Up arrow or Down arrow or J or K" })
      .length,
  ).toBe(1);
  fireEvent.change(filter(), { target: { value: "group or stack" } });
  expect(
    screen.getByRole("img", { name: "Left arrow or Right arrow" }),
  ).toBeTruthy();
});

test("the search keeps matching shortcuts and the groups that still have one", () => {
  render(<KeyboardShortcutsPage />);
  fireEvent.change(filter(), { target: { value: "resize" } });
  expect(groupNames()).toEqual(["Lists"]);
  const list = screen.getByRole("region", { name: "Lists" });
  expect(within(list).getByText(/Resize the list and detail/)).toBeTruthy();
  expect(within(list).queryByText(/Open the focused ticket/)).toBeNull();
  fireEvent.change(filter(), { target: { value: "divider" } });
  expect(groupNames()).toEqual(["Lists"]);
});

test("no match says so and Clear search brings everything back", () => {
  render(<KeyboardShortcutsPage />);
  fireEvent.change(filter(), { target: { value: "zzz" } });
  expect(screen.getByText("No shortcuts match “zzz”")).toBeTruthy();
  expect(screen.queryAllByRole("heading", { level: 2 })).toHaveLength(0);
  fireEvent.click(screen.getAllByRole("button", { name: "Clear search" })[0]!);
  expect((filter() as HTMLInputElement).value).toBe("");
  expect(groupNames()).toEqual([
    "Everywhere",
    "Lists",
    "Ticket",
    "Plans",
    "Graphs",
    "Whiteboards",
    "Chat",
    "Dialogs and menus",
  ]);
});

test("navigation sequences are spoken as ordered keys from the registry", () => {
  render(<KeyboardShortcutsPage />);
  for (const key of ["I", "A", "R", "D"])
    expect(screen.getByRole("img", { name: `G then ${key}` })).toBeTruthy();
  fireEvent.change(filter(), { target: { value: "G then D" } });
  expect(screen.getByText("Go to Documents")).toBeTruthy();
  expect(screen.queryByText("Go to Inbox")).toBeNull();
});

test("every listed row has a key, and no Inbox key is listed twice", () => {
  render(<KeyboardShortcutsPage />);
  expect(
    (SHORTCUTS as readonly Shortcut[]).filter(
      (item) => item.keys.length + (item.sequences?.length ?? 0) === 0,
    ),
  ).toEqual([]);
  expect(
    screen.getAllByText(/Mark the .*Inbox entry read or unread/),
  ).toHaveLength(1);
  expect(screen.getAllByText(/Snooze .*Inbox/)).toHaveLength(1);
  const seen = new Map<string, string>();
  for (const item of SHORTCUTS.filter((entry) => entry.scope === "Lists")) {
    const key = JSON.stringify(item.keys);
    if (key.includes('"E"') || key.includes('"H"')) {
      expect(seen.get(key), item.label).toBeUndefined();
      seen.set(key, item.label);
    }
  }
  expect(screen.queryByText("Review workspace notice")).toBeNull();
  expect(screen.queryByText("Go to Automations")).toBeNull();
  expect(screen.queryByText("Expand the New ticket draft")).toBeNull();
  expect(shortcutLabel("new-ticket")).not.toBe("");
});

test("the Escape key has one name, Esc, in every key and note", () => {
  for (const item of SHORTCUTS as readonly Shortcut[]) {
    expect(item.keys.flat(), item.id).not.toContain("Escape");
    expect(item.note ?? "", item.id).not.toMatch(/\bEscape\b/);
  }
  expect(shortcutLabel("attachments-back")).toMatch(/Esc/);
});

test("Quick Capture shortcut status waits 300 ms before showing Loading and never flashes Off", async () => {
  vi.useFakeTimers();
  const pending = deferred<{
    trayEnabled: boolean;
    keepInTrayOnClose: boolean;
    shortcut: string | null;
  }>();
  vi.spyOn(defaultQuickCaptureClient, "settings").mockReturnValue(
    pending.promise,
  );
  render(<KeyboardShortcutsPage />);

  const row =
    screen
      .getByText("Open Quick Capture")
      .closest("[data-slot='settings-row']") ?? document.body;
  act(() => vi.advanceTimersByTime(299));
  expect(within(row as HTMLElement).queryByText("Loading…")).toBeNull();
  expect(within(row as HTMLElement).queryByText("Off")).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(within(row as HTMLElement).getByText("Loading…")).toBeTruthy();

  await act(async () => {
    pending.resolve({
      trayEnabled: false,
      keepInTrayOnClose: false,
      shortcut: null,
    });
  });
  expect(within(row as HTMLElement).queryByText("Loading…")).toBeNull();
  expect(within(row as HTMLElement).getByText("Off")).toBeTruthy();
});
