// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  applyTheme,
  loadPreferences,
  resolveTheme,
  setSidebarPin,
  setPreference,
  sidebarPinsFor,
  useSidebarFolded,
} from "@/lib/preferences";

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

test("System follows the operating system while Light and Dark override it", () => {
  expect(resolveTheme("system", true)).toBe("dark");
  expect(resolveTheme("system", false)).toBe("light");
  expect(resolveTheme("dark", false)).toBe("dark");
  expect(resolveTheme("light", true)).toBe("light");
});

test("an old folded sidebar stays folded; an old open one was never a choice", () => {
  const stored = (value: object) => {
    localStorage.setItem("ticketd.preferences", JSON.stringify(value));
    return loadPreferences().sidebar;
  };
  expect(stored({ sidebarCollapsed: true })).toBe("folded");
  expect(stored({ sidebarCollapsed: false })).toBe("auto");
  expect(stored({ sidebar: "open", sidebarCollapsed: true })).toBe("open");
});

test("sidebar pins start empty and persist in order for each Workspace and record type", () => {
  localStorage.setItem("ticketd.preferences", '{"sidebar":"open"}');
  expect(sidebarPinsFor(loadPreferences(), "one", "projects")).toEqual([]);
  expect(setSidebarPin("one", "projects", "shared", true)).toBe(true);
  expect(setSidebarPin("one", "projects", "other", true)).toBe(true);
  expect(setSidebarPin("one", "projects", "shared", true)).toBe(true);
  expect(setSidebarPin("two", "projects", "other", true)).toBe(true);
  expect(sidebarPinsFor(loadPreferences(), "one", "projects")).toEqual([
    "shared",
    "other",
  ]);
  expect(sidebarPinsFor(loadPreferences(), "one", "agents")).toEqual([]);
  expect(sidebarPinsFor(loadPreferences(), "two", "projects")).toEqual([
    "other",
  ]);
  expect(setSidebarPin("one", "projects", "shared", false)).toBe(true);
  expect(sidebarPinsFor(loadPreferences(), "one", "projects")).toEqual([
    "other",
  ]);
  expect(loadPreferences().sidebar).toBe("open");
});

test("an unchosen sidebar follows the window; a choice holds at every width", () => {
  let narrow = false;
  const listeners = new Set<() => void>();
  vi.spyOn(window, "matchMedia").mockImplementation(
    () =>
      ({
        get matches() {
          return narrow;
        },
        addEventListener: (_: string, run: () => void) => listeners.add(run),
        removeEventListener: (_: string, run: () => void) =>
          listeners.delete(run),
      }) as unknown as MediaQueryList,
  );
  const { result } = renderHook(useSidebarFolded);
  const resize = (next: boolean) =>
    act(() => {
      narrow = next;
      listeners.forEach((run) => run());
    });
  resize(true);
  expect(result.current).toBe(true);
  resize(false);
  expect(result.current).toBe(false);
  act(() => void setPreference("sidebar", "folded"));
  expect(result.current).toBe(true);
  act(() => void setPreference("sidebar", "open"));
  resize(true);
  expect(result.current).toBe(false);
});

test("choices persist and unknown stored values fall back to defaults", () => {
  expect(loadPreferences()).toEqual({
    theme: "system",
    openTickets: "split",
    openDocuments: "split",
    openFiles: "split",
    ticketLayout: "list",
    planListDone: {},
    planLastLook: {},
    ticketRows: "simple",
    sidebar: "auto",
    sidebarGroups: {},
    sidebarOpened: {},
    sidebarPins: {},
    followCreated: true,
    notifyChats: true,
    attachmentDetails: false,
    attachmentWrap: true,
    documentsView: "current",
    documentsSort: "opened",
    documentGroups: {},
    fileGroups: {},
    setupHidden: false,
    setupFinished: false,
    settingsPage: "appearance",
    browserOpenLinks: "ask",
  });
  expect(setPreference("theme", "dark")).toBe(true);
  expect(setPreference("openTickets", "expanded")).toBe(true);
  expect(setPreference("browserOpenLinks", "in-app")).toBe(true);
  expect(loadPreferences()).toMatchObject({
    theme: "dark",
    openTickets: "expanded",
    browserOpenLinks: "in-app",
  });
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({
      theme: "neon",
      openTickets: "expanded",
      browserOpenLinks: "everywhere",
    }),
  );
  expect(loadPreferences()).toMatchObject({
    theme: "system",
    openTickets: "expanded",
    browserOpenLinks: "ask",
  });
});

test("the removed reminder switch left in storage is ignored", () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ notifyReminders: true, followCreated: false }),
  );
  const loaded = loadPreferences();
  expect(loaded.followCreated).toBe(false);
  expect(loaded).not.toHaveProperty("notifyReminders");
});

test("a choice that cannot be stored is reported", () => {
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  expect(setPreference("theme", "light")).toBe(false);
});

test("applying a theme marks the document root", () => {
  applyTheme("dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(document.documentElement.classList.contains("dark")).toBe(true);
  applyTheme("light");
  expect(document.documentElement.classList.contains("dark")).toBe(false);
});

test("the native window follows Light and Dark, and System hands control back", async () => {
  const { renderHook, act, cleanup } = await import("@testing-library/react");
  const { windowClient } = await import("@/lib/api/window");
  const { useThemeSync } = await import("@/lib/preferences");
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    value: () => ({
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    }),
  });
  const setTheme = vi.spyOn(windowClient, "setTheme").mockResolvedValue();
  renderHook(() => useThemeSync());
  expect(setTheme).toHaveBeenLastCalledWith(null);
  act(() => void setPreference("theme", "dark"));
  expect(setTheme).toHaveBeenLastCalledWith("dark");
  act(() => void setPreference("theme", "system"));
  expect(setTheme).toHaveBeenLastCalledWith(null);
  cleanup();
});

test("the window background follows the resolved theme", async () => {
  const { renderHook, act, cleanup } = await import("@testing-library/react");
  const { windowClient } = await import("@/lib/api/window");
  const { useThemeSync } = await import("@/lib/preferences");
  vi.spyOn(windowClient, "setTheme").mockResolvedValue();
  const bg = vi.spyOn(windowClient, "setBackgroundColor").mockResolvedValue();
  renderHook(() => useThemeSync());
  act(() => void setPreference("theme", "light"));
  expect(bg).toHaveBeenLastCalledWith("#FFFFFF");
  act(() => void setPreference("theme", "dark"));
  expect(bg).toHaveBeenLastCalledWith("#101010");
  cleanup();
});
