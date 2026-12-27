// @vitest-environment jsdom
import { renderHook, act } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import {
  TABS_SHORTCUT_EVENT,
  useNativeTabsShortcut,
  useTabsShortcuts,
} from "./use-tabs-shortcuts";

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(),
}));

describe("useTabsShortcuts native shortcut forwarding", () => {
  let listeners: Array<(event: { payload: unknown }) => void>;

  beforeEach(() => {
    vi.clearAllMocks();
    listeners = [];
    vi.mocked(listen).mockImplementation(async (eventName, cb) => {
      if (eventName === TABS_SHORTCUT_EVENT) {
        listeners.push(cb as (event: { payload: unknown }) => void);
      }
      return () => {
        const idx = listeners.indexOf(
          cb as (event: { payload: unknown }) => void,
        );
        if (idx >= 0) listeners.splice(idx, 1);
      };
    });
  });

  it("routes host-forwarded reserved shortcuts while Browser child webview has focus", async () => {
    const onOpenTerminal = vi.fn();
    const onNewTerminal = vi.fn();
    const onCloseActiveTab = vi.fn();
    const onSelectTabIndex = vi.fn();
    const onPalette = vi.fn();

    renderHook(() => {
      useNativeTabsShortcut("command-palette", onPalette);
      useTabsShortcuts({
        enabled: true,
        panelOpen: true,
        hasActiveTab: true,
        tabCount: 3,
        onOpenTerminal,
        onNewTerminal,
        onCloseActiveTab,
        onSelectTabIndex,
      });
    });

    await act(async () => {
      await Promise.resolve();
    });

    const emit = (payload: unknown) => {
      for (const listener of [...listeners]) {
        listener({ payload });
      }
    };

    act(() => {
      emit("command-palette");
      emit("open-terminal");
      emit("new-terminal");
      emit("close-tab");
      emit("select-tab-2");
      emit("select-tab-9"); // out of range for tabCount=3 -> ignored
      emit("bogus-command"); // rejected by Zod -> ignored
    });

    expect(onPalette).toHaveBeenCalledTimes(1);
    expect(onOpenTerminal).toHaveBeenCalledTimes(1);
    expect(onNewTerminal).toHaveBeenCalledTimes(1);
    expect(onCloseActiveTab).toHaveBeenCalledTimes(1);
    expect(onSelectTabIndex).toHaveBeenCalledWith(1);
    expect(onSelectTabIndex).toHaveBeenCalledTimes(1);
  });
});
