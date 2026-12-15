// @vitest-environment jsdom
import type { ComponentType } from "react";
import { afterEach, expect, test, vi } from "vitest";

const lazyGate = vi.hoisted(() => {
  type Entry = {
    promise: Promise<void>;
    resolve: () => void;
    reject: (reason?: unknown) => void;
  };
  const held = new Map<string, Entry>();
  const calls = new Map<string, number>();

  function createEntry(): Entry {
    let resolve!: () => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<void>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    return { promise, resolve, reject };
  }

  return {
    held,
    calls,
    hold(pattern: string) {
      held.set(pattern, createEntry());
    },
    release(pattern: string) {
      const entry = held.get(pattern);
      held.delete(pattern);
      entry?.resolve();
    },
    reject(pattern: string, reason: unknown) {
      const entry = held.get(pattern);
      held.delete(pattern);
      entry?.reject(reason);
    },
    clear() {
      held.clear();
      calls.clear();
    },
  };
});

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);
vi.mock("@/app/lazy-view", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/app/lazy-view")>();
  return {
    ...actual,
    lazyView<P extends object>(
      load: () => Promise<ComponentType<P>>,
      Fallback?: ComponentType<P>,
    ) {
      const source = load.toString();
      return actual.lazyView(async () => {
        for (const pattern of [
          "Inbox",
          "SettingsView",
          "SettingsNav",
          "WorkspaceGraph",
        ]) {
          if (source.includes(pattern)) {
            lazyGate.calls.set(pattern, (lazyGate.calls.get(pattern) ?? 0) + 1);
            const entry = lazyGate.held.get(pattern);
            if (entry) await entry.promise;
          }
        }
        return load();
      }, Fallback);
    },
  };
});

import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { App } from "@/app/App";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  bridge,
  bulkTicket,
  graphAvailability,
  setupAppTestLifecycle,
} from "./app-test-harness";

setupAppTestLifecycle({ preload: false });

afterEach(() => {
  lazyGate.clear();
});

test("G then I keeps the outgoing Tickets pane visible while Inbox loads, then switches", async () => {
  lazyGate.hold("Inbox");
  bridge.invoke.mockImplementation((command: string, args?: unknown) => {
    if (command === "workspace_info")
      return { tickets: 1, documents: 0, projects: 0, active_plans: 0 };
    if (command === "find_tickets")
      return [bulkTicket(1, { title: "First task" })];
    return bridgeDefault(command, args as never);
  });

  render(<App />);
  expect(await screen.findByText("First task")).toBeTruthy();

  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key: "i" });

  // Sidebar highlights Inbox while the outgoing Tickets pane remains non-empty on screen.
  expect(
    screen.getByRole("button", { name: /^Inbox/ }).getAttribute("aria-current"),
  ).toBe("page");
  const main = screen.getByRole("main");
  expect(screen.getByText("First task")).toBeTruthy();
  expect(main.textContent?.trim()).not.toBe("");

  await act(async () => {
    lazyGate.release("Inbox");
    await Promise.resolve();
  });
  expect(await screen.findByRole("heading", { name: "Inbox" })).toBeTruthy();
});

test("leaving FirstRunGuide for unloaded Settings keeps FirstRunGuide visible instead of a blank pane", async () => {
  lazyGate.hold("SettingsView");
  lazyGate.hold("SettingsNav");
  bridge.invoke.mockImplementation((command: string, args?: unknown) =>
    bridgeDefault(command, args as never),
  );

  render(<App />);
  const guide = await screen.findByRole("region", {
    name: "Your workspace is ready",
  });
  fireEvent.click(
    within(guide).getByRole("button", { name: "Set up ticketd" }),
  );

  // FirstRunGuide stays mounted and visible while Settings chunks are pending.
  expect(
    screen.getByRole("region", { name: "Your workspace is ready" }),
  ).toBeTruthy();
  expect(screen.getByRole("main").textContent?.trim()).not.toBe("");

  await act(async () => {
    lazyGate.release("SettingsView");
    lazyGate.release("SettingsNav");
    await Promise.resolve();
  });
  expect(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  ).toBeTruthy();
});

test("WorkspaceGraph load failure shows LoadFailure without retrying or blanking the pane", async () => {
  graphAvailability.workspaceGraphEnabled = true;
  lazyGate.hold("WorkspaceGraph");
  bridge.invoke.mockImplementation((command: string, args?: unknown) => {
    if (command === "workspace_info")
      return { tickets: 1, documents: 0, projects: 0, active_plans: 0 };
    if (command === "find_tickets")
      return [bulkTicket(1, { title: "First task" })];
    return bridgeDefault(command, args as never);
  });

  render(<App />);
  expect(await screen.findByText("First task")).toBeTruthy();

  fireEvent.click(
    await screen.findByRole("button", { name: "Workspace graph" }),
  );
  // Outgoing view stays visible while WorkspaceGraph attempts to load.
  expect(screen.getByText("First task")).toBeTruthy();

  await act(async () => {
    lazyGate.reject("WorkspaceGraph", new Error("Failed to fetch module"));
    await Promise.resolve();
  });
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load this view",
  );
  expect(lazyGate.calls.get("WorkspaceGraph")).toBe(1);
});
