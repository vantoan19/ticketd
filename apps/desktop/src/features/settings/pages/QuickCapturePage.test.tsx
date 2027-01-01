// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { deferred } from "@/lib/workspace-reads/test-support";
import type { QuickCaptureClient } from "@/features/quick-capture/client";
import { QuickCapturePage } from "./QuickCapturePage";

afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

function makeClient(
  overrides: Partial<QuickCaptureClient> = {},
): QuickCaptureClient {
  let stored = {
    trayEnabled: true,
    keepInTrayOnClose: true,
    shortcut: "Alt+Shift+T" as string | null,
  };
  return {
    context: vi.fn(async () => ({
      activeProjectId: null,
      uploadLimit: 100 * 1024 * 1024,
      interactiveCaptureSupported: true,
      displayCaptureSupported: false,
      platform: "macos",
    })),
    projects: vi.fn(async () => []),
    plans: vi.fn(async () => []),
    tags: vi.fn(async () => []),
    noteTags: vi.fn(async () => []),
    submit: vi.fn(),
    hide: vi.fn(async () => {}),
    setBlurGuard: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    captureScreenshot: vi.fn(async () => ({ status: "cancelled" as const })),
    captureDisplay: vi.fn(async () => null),
    recordDisplay: vi.fn(async () => null),
    screenCapturePermission: vi.fn(async () => ({
      supported: true,
      status: "denied" as const,
    })),
    openScreenCaptureSettings: vi.fn(async () => {}),
    settings: vi.fn(async () => stored),
    setSettings: vi.fn(async (next) => {
      stored = next;
      return stored;
    }),
    shortcutStatus: vi.fn(async () => ({
      configured: stored.shortcut,
      active: stored.shortcut !== null,
      error: null,
    })),
    setActiveProject: vi.fn(async () => {}),
    notifyCreated: vi.fn(async () => {}),
    ...overrides,
  };
}

describe("QuickCapturePage", () => {
  it("toggles tray and keep-in-tray switches and saves via client", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCapturePage client={client} />);

    const traySwitch = screen.getByRole("switch", {
      name: "Show icon in menu bar",
    });
    const keepSwitch = screen.getByRole("switch", {
      name: "Keep running in tray when closing the window",
    });
    await waitFor(() => {
      expect((keepSwitch as HTMLButtonElement).disabled).toBe(false);
    });
    expect(traySwitch.getAttribute("aria-checked")).toBe("true");
    expect(keepSwitch.getAttribute("aria-checked")).toBe("true");

    await user.click(keepSwitch);
    await waitFor(() => {
      expect(client.setSettings).toHaveBeenCalledWith({
        trayEnabled: true,
        keepInTrayOnClose: false,
        shortcut: "Alt+Shift+T",
      });
    });
  });

  it("records, clears, and resets the global shortcut and surfaces registration conflicts", async () => {
    const user = userEvent.setup();
    const client = makeClient({
      shortcutStatus: vi.fn(async () => ({
        configured: "Super+Shift+K",
        active: false,
        error: "Shortcut is unavailable or in use by another app",
      })),
    });
    render(<QuickCapturePage client={client} />);

    const changeBtn = screen.getByRole("button", { name: "Change" });
    await waitFor(() => {
      expect((changeBtn as HTMLButtonElement).disabled).toBe(false);
    });
    await user.click(changeBtn);
    expect(screen.getByText("Press keys…")).toBeTruthy();

    fireEvent.keyDown(window, {
      key: "k",
      code: "KeyK",
      metaKey: true,
      shiftKey: true,
    });
    await waitFor(() => {
      expect(client.setSettings).toHaveBeenCalledWith({
        trayEnabled: true,
        keepInTrayOnClose: true,
        shortcut: "Super+Shift+K",
      });
    });
    expect(
      screen.getByText("Shortcut is unavailable or in use by another app"),
    ).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Clear" }));
    await waitFor(() => {
      expect(screen.getByText("Off")).toBeTruthy();
    });
  });

  it("shows macOS Screen Recording status and opens System Settings", async () => {
    const user = userEvent.setup();
    const client = makeClient();
    render(<QuickCapturePage client={client} />);

    await waitFor(() => {
      expect(screen.getByText("Denied on last capture")).toBeTruthy();
    });
    await user.click(
      screen.getByRole("button", { name: "Open System Settings" }),
    );
    expect(client.openScreenCaptureSettings).toHaveBeenCalledTimes(1);
  });

  it("keeps Menu bar before Global shortcut and hides Screen capture when unsupported", async () => {
    const client = makeClient({
      screenCapturePermission: vi.fn(async () => ({
        supported: false,
        status: "unknown" as const,
      })),
    });
    render(<QuickCapturePage client={client} />);

    await waitFor(() => {
      expect(
        screen.queryByRole("heading", { level: 2, name: "Screen capture" }),
      ).toBeNull();
    });
    expect(screen.queryByText("Screen Recording permission")).toBeNull();
    expect(
      screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent),
    ).toEqual(["Menu bar", "Global shortcut"]);
  });

  it("disables preference writes on settings load failure and lets the user retry", async () => {
    const user = userEvent.setup();
    let failOnce = true;
    const client = makeClient({
      settings: vi.fn(async () => {
        if (failOnce) {
          failOnce = false;
          throw new Error("Could not read preferences");
        }
        return {
          trayEnabled: true,
          keepInTrayOnClose: true,
          shortcut: "Alt+Shift+T",
        };
      }),
    });
    render(<QuickCapturePage client={client} />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    });
    expect(
      (
        screen.getByRole("switch", {
          name: "Show icon in menu bar",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);

    await user.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(
        (
          screen.getByRole("switch", {
            name: "Show icon in menu bar",
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false);
    });
  });

  it("waits 300 ms before showing Loading for the shortcut status and never flashes Off", async () => {
    vi.useFakeTimers();
    const pending = deferred<{
      trayEnabled: boolean;
      keepInTrayOnClose: boolean;
      shortcut: string | null;
    }>();
    const client = makeClient({
      settings: vi.fn(() => pending.promise),
    });
    render(<QuickCapturePage client={client} />);

    act(() => vi.advanceTimersByTime(299));
    expect(screen.queryByText("Loading…")).toBeNull();
    expect(screen.queryByText("Off")).toBeNull();

    act(() => vi.advanceTimersByTime(1));
    expect(screen.getByText("Loading…")).toBeTruthy();

    await act(async () => {
      pending.resolve({
        trayEnabled: false,
        keepInTrayOnClose: false,
        shortcut: null,
      });
    });
    expect(screen.queryByText("Loading…")).toBeNull();
    expect(screen.getByText("Off")).toBeTruthy();
  });
});
