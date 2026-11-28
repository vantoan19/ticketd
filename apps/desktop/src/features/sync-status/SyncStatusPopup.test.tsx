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
  fireEvent.pointerDown(row, { pointerType: "touch" });
  fireEvent.click(row, { detail: 1 });
  const primary = screen.getByRole("button", { name: "Set up" });
  expect(document.activeElement).toBe(primary);
});

it.each(["cancel", "outside"] as const)(
  "restores keyboard focus behavior after a %s pointer press",
  async (end) => {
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
    fireEvent.pointerDown(row, { pointerType: "mouse", pointerId: 1 });
    if (end === "cancel")
      fireEvent.pointerCancel(row, { pointerType: "mouse", pointerId: 1 });
    else
      fireEvent.pointerUp(document.body, {
        pointerType: "mouse",
        pointerId: 1,
      });
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(row);
    expect(
      screen.getByRole("region", { name: "Google Drive details" }),
    ).toBeTruthy();
  },
);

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
