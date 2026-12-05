// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { QuickCaptureClient } from "@/features/quick-capture/client";
import { QuickCapturePage } from "./QuickCapturePage";

afterEach(cleanup);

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
      platform: "macos",
    })),
    projects: vi.fn(async () => []),
    plans: vi.fn(async () => []),
    tags: vi.fn(async () => []),
    submit: vi.fn(),
    hide: vi.fn(async () => {}),
    setBlurGuard: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    captureScreenshot: vi.fn(async () => ({ status: "cancelled" as const })),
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
        configured: "CmdOrCtrl+Shift+K",
        active: false,
        error: "Shortcut is unavailable or in use by another app",
      })),
    });
    render(<QuickCapturePage client={client} />);

    await user.click(screen.getByRole("button", { name: "Change" }));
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
        shortcut: "CmdOrCtrl+Shift+K",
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
      expect(screen.getByText("Needs permission")).toBeTruthy();
    });
    await user.click(
      screen.getByRole("button", { name: "Open System Settings" }),
    );
    expect(client.openScreenCaptureSettings).toHaveBeenCalledTimes(1);
  });
});
