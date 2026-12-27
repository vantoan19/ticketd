// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { SyncStatusPopup } from "./SyncStatusPopup";

afterEach(cleanup);

it("keeps the most urgent status visible while another row syncs", async () => {
  const user = userEvent.setup();
  render(
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            { id: "drive", name: "Google Drive", icon: null, busy: true },
            { id: "backups", name: "Backups", icon: null, urgency: "offline" },
          ],
        },
        {
          id: "sources",
          label: "Ticket sources",
          rows: [
            { id: "github", name: "GitHub", icon: null, urgency: "attention" },
          ],
        },
      ]}
      links={[
        { label: "Sync settings", onClick: vi.fn() },
        { label: "Manage connections", onClick: vi.fn() },
      ]}
    />,
  );
  const trigger = screen.getByRole("button", {
    name: "Sync status: 1 thing needs you",
  });
  expect(trigger.querySelector("[data-tone=attention]")).not.toBeNull();
  expect(trigger.querySelector("[data-spinning]")).not.toBeNull();
  await user.click(trigger);
  expect(
    screen.getByRole("heading", { name: "1 thing needs you" }),
  ).not.toBeNull();
});

it("moves focus from rows into one card, back to its row, and back to the trigger", async () => {
  const user = userEvent.setup();
  const openSettings = vi.fn();
  render(
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            { id: "drive", name: "Google Drive", icon: null, card: {} },
            {
              id: "backups",
              name: "Backups",
              icon: null,
              card: {
                links: [{ label: "Open Backups", onClick: openSettings }],
              },
            },
          ],
        },
      ]}
      links={[]}
    />,
  );
  const trigger = screen.getByRole("button", { name: /Sync status/ });
  trigger.focus();
  await user.keyboard("{Enter}{ArrowDown}");
  const drive = screen.getByRole("button", { name: "Google Drive" });
  expect(document.activeElement).toBe(drive);
  expect(
    screen.getByRole("region", { name: "Google Drive details" }),
  ).not.toBeNull();
  await user.keyboard("{ArrowDown}{ArrowRight}");
  expect(
    screen.queryByRole("region", { name: "Google Drive details" }),
  ).toBeNull();
  const backups = screen.getByRole("button", { name: "Backups" });
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Open Backups" }),
  );
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(backups);
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(trigger);
});

it("opens after pointer rest and holds the card over the gap until the pointer leaves", () => {
  vi.useFakeTimers();
  try {
    render(
      <SyncStatusPopup
        groups={[
          {
            id: "workspace",
            label: "Workspace",
            rows: [{ id: "drive", name: "Google Drive", icon: null, card: {} }],
          },
        ]}
        links={[]}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
    const row = screen.getByRole("button", { name: "Google Drive" });
    fireEvent.pointerOver(row, { pointerType: "mouse" });
    act(() => vi.advanceTimersByTime(149));
    expect(
      screen.queryByRole("region", { name: "Google Drive details" }),
    ).toBeNull();
    act(() => vi.advanceTimersByTime(1));
    const card = screen.getByRole("region", { name: "Google Drive details" });
    fireEvent.pointerOut(row, { pointerType: "mouse" });
    act(() => vi.advanceTimersByTime(50));
    fireEvent.pointerOver(card, { pointerType: "mouse" });
    act(() => vi.advanceTimersByTime(100));
    expect(screen.getByRole("region", { name: "Google Drive details" })).toBe(
      card,
    );
    fireEvent.pointerOut(card, { pointerType: "mouse" });
    act(() => vi.advanceTimersByTime(79));
    expect(screen.getByRole("region", { name: "Google Drive details" })).toBe(
      card,
    );
    act(() => vi.advanceTimersByTime(1));
    expect(
      screen.queryByRole("region", { name: "Google Drive details" }),
    ).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

it("opens an obscured row's card by touch without a hover delay", () => {
  render(
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            {
              id: "drive",
              name: "Google Drive",
              icon: null,
              card: { primary: { label: "Set up", onClick: vi.fn() } },
            },
          ],
        },
      ]}
      links={[]}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
  const row = screen.getByRole("button", { name: "Google Drive" });
  const touch = { pointerType: "touch", pointerId: 1, isPrimary: true };
  fireEvent.pointerDown(row, touch);
  fireEvent.pointerUp(row, touch);
  fireEvent.click(row, { detail: 1 });
  const primary = screen.getByRole("button", { name: "Set up" });
  expect(document.activeElement).toBe(primary);
});

it("replaces the summary on a narrow screen and returns to the provider row", async () => {
  const original = window.matchMedia.bind(window);
  const media = vi
    .spyOn(window, "matchMedia")
    .mockImplementation((query) =>
      query === "(max-width: 767px)"
        ? { ...original(query), matches: true }
        : original(query),
    );
  try {
    const user = userEvent.setup();
    render(
      <SyncStatusPopup
        groups={[
          {
            id: "workspace",
            label: "Workspace",
            rows: [{ id: "drive", name: "Google Drive", icon: null, card: {} }],
          },
        ]}
        links={[]}
      />,
    );
    await user.click(screen.getByRole("button", { name: /Sync status/ }));
    await user.keyboard("{ArrowDown}{ArrowRight}");
    expect(
      screen.getByRole("region", { name: "Google Drive details" }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Google Drive" })).toBeNull();
    await user.keyboard("{ArrowLeft}");
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Google Drive" }),
    );
  } finally {
    media.mockRestore();
  }
});

it.each([
  { name: "canceled", start: 0, end: "cancel" },
  { name: "released outside", start: 0, end: "outside" },
  { name: "secondary", start: 2, end: "row" },
  { name: "chorded", start: 0, end: "row" },
  { name: "held", start: 0, end: "held" },
])(
  "opens a card on keyboard focus after a $name pointer press",
  async ({ start, end }) => {
    const user = userEvent.setup();
    render(
      <SyncStatusPopup
        groups={[
          {
            id: "workspace",
            label: "Workspace",
            rows: [{ id: "drive", name: "Google Drive", icon: null, card: {} }],
          },
        ]}
        links={[]}
      />,
    );
    await user.click(screen.getByRole("button", { name: /Sync status/ }));
    const row = screen.getByRole("button", { name: "Google Drive" });
    const mouse = { pointerType: "mouse", pointerId: 1, isPrimary: true };
    fireEvent.pointerDown(row, { ...mouse, button: start });
    if (end === "cancel") fireEvent.pointerCancel(row, mouse);
    else if (end === "outside") fireEvent.pointerUp(document.body, mouse);
    else if (end === "row") fireEvent.pointerUp(row, { ...mouse, button: 2 });
    if (end === "held") await user.keyboard("{ArrowDown}");
    else act(() => row.focus());
    expect(document.activeElement).toBe(row);
    expect(row.getAttribute("aria-expanded")).toBe("true");
  },
);

it("returns keyboard focus to the row when its action starts syncing", async () => {
  const user = userEvent.setup();
  const refresh = vi.fn();
  const popup = (busy: boolean) => (
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            {
              id: "drive",
              name: "Google Drive",
              icon: null,
              busy,
              action: { label: "Sync now", onClick: refresh },
              card: {},
            },
            { id: "backups", name: "Backups", icon: null, card: {} },
          ],
        },
      ]}
      links={[]}
    />
  );
  const { rerender } = render(popup(false));
  await user.click(screen.getByRole("button", { name: /Sync status/ }));
  await user.keyboard("{ArrowDown}");
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Sync now" }),
  );
  await user.keyboard("{Enter}");
  expect(refresh).toHaveBeenCalledTimes(1);
  rerender(popup(true));
  expect(screen.queryByRole("button", { name: "Sync now" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Google Drive" }),
  );
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Backups" }),
  );
});

it("routes arrows from a row action and leaves Enter to the action button", async () => {
  const user = userEvent.setup();
  const refresh = vi.fn();
  render(
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            {
              id: "drive",
              name: "Google Drive",
              icon: null,
              action: { label: "Sync now", onClick: refresh },
              card: { links: [{ label: "Drive settings", onClick: vi.fn() }] },
            },
            { id: "backups", name: "Backups", icon: null, card: {} },
          ],
        },
      ]}
      links={[]}
    />,
  );
  await user.click(screen.getByRole("button", { name: /Sync status/ }));
  await user.keyboard("{ArrowDown}");
  const action = screen.getByRole("button", { name: "Sync now" });
  act(() => action.focus());
  await user.keyboard("{Enter}{ArrowRight}");
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Drive settings" }),
  );
  await user.keyboard("{Escape}");
  act(() => action.focus());
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Backups" }),
  );
});

it("places narrow 3-action status cards in an F2 PopoverFooter with compact utility icons left and primary right", async () => {
  const user = userEvent.setup();
  const onOpenDrive = vi.fn();
  const onSettings = vi.fn();
  const onReview = vi.fn();
  render(
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            {
              id: "drive",
              name: "Google Drive",
              icon: null,
              urgency: "attention",
              card: {
                description: "1 record changed on two computers.",
                primary: {
                  label: "Review",
                  onClick: onReview,
                  closeOnSelect: true,
                },
                links: [
                  {
                    label: "Open in Google Drive",
                    external: true,
                    closeOnSelect: false,
                    onClick: onOpenDrive,
                  },
                  {
                    label: "Settings",
                    onClick: onSettings,
                  },
                ],
              },
            },
          ],
        },
      ]}
      links={[]}
    />,
  );

  await user.click(screen.getByRole("button", { name: /Sync status/ }));
  fireEvent.click(screen.getByRole("button", { name: "Google Drive" }), {
    detail: 1,
  });

  const card = screen.getByRole("region", { name: "Google Drive details" });
  const footer = card.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");

  const leading = footer?.querySelector('[data-slot="popover-footer-leading"]');
  const trailing = footer?.querySelector(
    '[data-slot="popover-footer-trailing"]',
  );
  const openDrive = screen.getByRole("button", {
    name: "Open in Google Drive",
  });
  const settings = screen.getByRole("button", { name: "Settings" });
  const review = screen.getByRole("button", { name: "Review" });

  expect(leading?.contains(openDrive)).toBe(true);
  expect(leading?.contains(settings)).toBe(true);
  expect(trailing?.contains(review)).toBe(true);
  // Compact icon utilities on narrow 3-action popovers never render wide text labels.
  expect(openDrive.textContent).toBe("");
  expect(settings.textContent).toBe("");

  await user.click(openDrive);
  expect(onOpenDrive).toHaveBeenCalledTimes(1);
  await user.click(review);
  expect(onReview).toHaveBeenCalledTimes(1);
});

it("opens the card on the first problem from the top", async () => {
  const user = userEvent.setup();
  render(
    <SyncStatusPopup
      groups={[
        {
          id: "workspace",
          label: "Workspace",
          rows: [
            { id: "drive", name: "Google Drive", icon: null, card: {} },
            {
              id: "backups",
              name: "Backups",
              icon: null,
              urgency: "attention",
              card: {},
            },
            {
              id: "codex",
              name: "Codex",
              icon: null,
              urgency: "attention",
              card: {},
            },
          ],
        },
      ]}
      links={[]}
    />,
  );
  await user.click(screen.getByRole("button", { name: /Sync status/ }));
  expect(
    screen.getByRole("region", { name: "Backups details" }),
  ).not.toBeNull();
});
