// @vitest-environment jsdom
import { vi } from "vitest";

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

import * as webviewScale from "@/lib/webview-scale";
import {
  act,
  fireEvent,
  render,
  waitFor,
  screen,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import userEvent from "@testing-library/user-event";
import { App } from "@/app/App";
import {
  attachmentBrowseFixture,
  bridgeDefault,
  mockFileViewReads,
} from "@/test/bridge-defaults";
import {
  bridge,
  bulkTicket,
  dialogAnimationSignals,
  healthyCli,
  hideSetupChecklist,
  installNativeZoomBridge,
  nativeZoomCalls,
  resizeViewport,
  setupAppTestLifecycle,
  sidebarNewTicket,
  viewportListeners,
  viewportState,
  openFiles,
} from "./app-test-harness";

setupAppTestLifecycle();

test.each([
  { platform: "MacIntel", modifiers: { metaKey: true } },
  { platform: "Win32", modifiers: { ctrlKey: true } },
])(
  "page zoom reaches exactly 200% with $platform shortcuts and resets while typing",
  async ({ platform, modifiers }) => {
    const platformStub = vi
      .spyOn(navigator, "platform", "get")
      .mockReturnValue(platform);
    bridge.invoke.mockImplementation(bridgeDefault);
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    // Exercise the real Tauri SDK over the existing fake native IPC boundary.
    const uninstall = installNativeZoomBridge();
    try {
      for (const [index, key] of ["=", "+", "+", "=", "="].entries()) {
        fireEvent.keyDown(document.body, {
          key,
          ...modifiers,
          shiftKey: key === "+" && index === 1,
        });
        await act(async () => {});
      }
      expect(nativeZoomCalls().map(([, args]) => args)).toEqual([
        { label: "main", value: 1.1 },
        { label: "main", value: 1.25 },
        { label: "main", value: 1.5 },
        { label: "main", value: 1.75 },
        { label: "main", value: 2 },
      ]);
      expect(await screen.findByText("Zoom 200%")).toBeTruthy();
      // At the bound, another alias (a plus without Shift) cannot overshoot.
      fireEvent.keyDown(document.body, { key: "+", ...modifiers });
      await act(async () => {});
      expect(nativeZoomCalls()).toHaveLength(5);
      fireEvent.click(sidebarNewTicket());
      const title = await screen.findByRole("textbox", { name: "Title" });
      title.focus();
      fireEvent.keyDown(title, { key: "-", ...modifiers });
      await waitFor(() =>
        expect(bridge.invoke).toHaveBeenCalledWith(
          "plugin:webview|set_webview_zoom",
          { label: "main", value: 1.75 },
        ),
      );
      fireEvent.keyDown(title, { key: "0", ...modifiers });
      expect(await screen.findByText("Zoom 100%")).toBeTruthy();
      expect(document.activeElement).toBe(title);
      for (let step = 0; step < 6; step += 1) {
        fireEvent.keyDown(title, { key: "-", ...modifiers });
        await act(async () => {});
      }
      expect(await screen.findByText("Zoom 50%")).toBeTruthy();
      expect(
        nativeZoomCalls()
          .slice(-4)
          .map(([, args]) => args),
      ).toEqual([
        { label: "main", value: 0.9 },
        { label: "main", value: 0.75 },
        { label: "main", value: 0.67 },
        { label: "main", value: 0.5 },
      ]);
      fireEvent.keyDown(title, { key: "0", ...modifiers });
      expect(await screen.findByText("Zoom 100%")).toBeTruthy();
      const calls = nativeZoomCalls().length;
      fireEvent.keyDown(title, { key: "+" });
      fireEvent.keyDown(title, { key: "=", ...modifiers, isComposing: true });
      fireEvent.keyDown(title, { key: "=", ...modifiers, altKey: true });
      await act(async () => {});
      expect(nativeZoomCalls()).toHaveLength(calls);
    } finally {
      uninstall();
      platformStub.mockRestore();
    }
  },
);

test("page zoom palette actions share keyboard operations, current values and registry hints", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  await screen.findByRole("button", { name: "Settings" });
  const uninstall = installNativeZoomBridge();
  try {
    for (const [label, percent] of [
      ["Zoom in", 110],
      ["Zoom out", 100],
      ["Reset zoom", 100],
    ] as const) {
      if (label === "Reset zoom") {
        fireEvent.keyDown(document.body, { key: "=", ctrlKey: true });
        expect(await screen.findByText("Zoom 110%")).toBeTruthy();
      }
      fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
      const input = await screen.findByRole("combobox", {
        name: "Search tickets and destinations",
      });
      fireEvent.change(input, { target: { value: `> ${label}` } });
      const option = await screen.findByRole("option", {
        name: new RegExp(label),
      });
      expect(option.textContent).toContain(
        label === "Zoom in" ? "100%" : "110%",
      );
      expect(option.textContent).toContain(
        label === "Zoom in"
          ? "Ctrl++"
          : label === "Zoom out"
            ? "Ctrl+-"
            : "Ctrl+0",
      );
      expect(
        option.querySelector('[data-slot="command-shortcut"] kbd'),
      ).toBeNull();
      expect(option.querySelector("kbd")).toBeNull();
      expect(option.getAttribute("aria-keyshortcuts")).toContain("Control+");
      fireEvent.click(option);
      expect(await screen.findByText(`Zoom ${percent}%`)).toBeTruthy();
      expect(bridge.invoke).toHaveBeenCalledWith(
        "plugin:webview|set_webview_zoom",
        { label: "main", value: percent / 100 },
      );
    }
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Keyboard shortcuts" }),
    );
    const filter = await screen.findByRole("searchbox", {
      name: "Filter shortcuts",
    });
    fireEvent.change(filter, { target: { value: "zoom" } });
    expect(await screen.findByText("Zoom in")).toBeTruthy();
    expect(screen.getByText("Zoom out")).toBeTruthy();
    expect(screen.getByText("Reset zoom")).toBeTruthy();
  } finally {
    uninstall();
  }
});

test.each([false, true])(
  "page zoom serializes rapid keys and a pending reset wins over stale targets (first fails: %s)",
  async (firstFails) => {
    let finish: (() => void) | undefined;
    bridge.invoke.mockImplementation((command: string, args: unknown) => {
      if (command === "plugin:webview|set_webview_zoom" && !finish)
        return new Promise<void>((resolve, reject) => {
          finish = () =>
            firstFails ? reject(new Error("First zoom rejected")) : resolve();
        });
      return bridgeDefault(
        command,
        args as Parameters<typeof bridgeDefault>[1],
      );
    });
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    const uninstall = installNativeZoomBridge();
    try {
      for (let step = 0; step < 5; step += 1)
        fireEvent.keyDown(document.body, { key: "=", ctrlKey: true });
      fireEvent.keyDown(document.body, { key: "0", ctrlKey: true });
      expect(nativeZoomCalls().map(([, args]) => args)).toEqual([
        { label: "main", value: 1.1 },
      ]);
      expect(screen.queryByText("Zoom 110%")).toBeNull();
      expect(screen.queryByText("Zoom 200%")).toBeNull();
      await act(async () => finish?.());
      expect(await screen.findByText("Zoom 100%")).toBeTruthy();
      expect(nativeZoomCalls().map(([, args]) => args)).toEqual([
        { label: "main", value: 1.1 },
        { label: "main", value: 1 },
      ]);
    } finally {
      uninstall();
    }
  },
);

test("page zoom keeps the applied value on native failure, exposes raw Details and retries the failed action", async () => {
  const user = userEvent.setup();
  let fail = false;
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "plugin:webview|set_webview_zoom" && fail)
      return Promise.reject(
        new Error("Webview zoom permission rejected: native diagnostic"),
      );
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  render(<App />);
  await screen.findByRole("button", { name: "Settings" });
  const uninstall = installNativeZoomBridge();
  try {
    fireEvent.keyDown(document.body, { key: "=", ctrlKey: true });
    expect(await screen.findByText("Zoom 110%")).toBeTruthy();
    fail = true;
    fireEvent.keyDown(document.body, { key: "=", ctrlKey: true });
    const first = await screen.findByRole("alert");
    expect(first.textContent).toContain("Couldn’t change zoom.");
    expect(screen.queryByText("Zoom 125%")).toBeNull();
    expect(screen.queryByText(/native diagnostic/)).toBeNull();
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    const input = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(input, { target: { value: "> Zoom in" } });
    const option = await screen.findByRole("option", { name: /Zoom in/ });
    expect(option.textContent).toContain("110%");
    // The palette retries the same native action and retains the same prior zoom.
    await user.click(option);
    // Its own failure replaces the first line, which would close Details opened there.
    const failure = await waitFor(() => {
      const alert = screen.getByRole("alert");
      expect(alert).not.toBe(first);
      return alert;
    });
    await user.click(within(failure).getByRole("button", { name: "Details" }));
    expect(
      await screen.findByText(
        "Webview zoom permission rejected: native diagnostic",
      ),
    ).toBeTruthy();
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Copy details" }),
      ),
    );
    await user.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByText(/native diagnostic/)).toBeNull(),
    );
    expect(screen.getByRole("alert")).toBe(failure);
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    expect(document.activeElement).toBe(
      within(failure).getByRole("button", { name: "Details" }),
    );
    fail = false;
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(nativeZoomCalls().map(([, args]) => args)).toEqual([
      { label: "main", value: 1.1 },
      { label: "main", value: 1.25 },
      { label: "main", value: 1.25 },
      { label: "main", value: 1.25 },
    ]);
    expect(await screen.findByText("Zoom 125%")).toBeTruthy();
    screen.getByRole("button", { name: "Dismiss" }).focus();
    await user.keyboard("{Escape}");
    expect(screen.queryByText("Zoom 125%")).toBeNull();
    fireEvent.keyDown(document.body, { key: "0", ctrlKey: true });
    expect(await screen.findByText("Zoom 100%")).toBeTruthy();
  } finally {
    uninstall();
  }
});

test("responsive navigation preserves logical focus when the focused sidebar control disappears", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const settings = await screen.findByRole("button", { name: "Settings" });
  fireEvent.click(settings);
  fireEvent.click(
    await screen.findByRole("button", { name: "Back to All tickets" }),
  );
  const returned = await screen.findByRole("button", { name: "Settings" });
  expect(document.activeElement).toBe(returned);
  act(() => resizeViewport(true));
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Open navigation" }),
  );
  const search = screen.getByRole("button", { name: "Search" });
  search.focus();
  act(() => resizeViewport(false));
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Search or jump to…" }),
  );
  act(() => resizeViewport(true));
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Search" }),
  );
});

test("palette Reset zoom restores the visible Search equivalent when native zoom replaces its narrow opener", async () => {
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (
      command === "plugin:window|set_background_color" ||
      command === "plugin:webview|set_webview_background_color"
    )
      return;
    if (command === "plugin:webview|set_webview_zoom") {
      resizeViewport((args as { value: number }).value >= 1.75);
      return;
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  render(<App />);
  const settings = await screen.findByRole("button", { name: "Settings" });
  settings.focus();
  const uninstall = installNativeZoomBridge();
  try {
    for (let step = 0; step < 5; step += 1) {
      fireEvent.keyDown(document.activeElement!, { key: "=", ctrlKey: true });
      await act(async () => {});
    }
    expect(await screen.findByText("Zoom 200%")).toBeTruthy();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Open navigation" }),
    );
    const search = screen.getByRole("button", { name: "Search" });
    // A pointer invocation does not have to focus the button first.
    fireEvent.click(search);
    const filter = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(filter, { target: { value: "> Reset zoom" } });
    fireEvent.keyDown(filter, { key: "Enter" });
    expect(await screen.findByText("Zoom 100%")).toBeTruthy();
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Search or jump to…" }),
      ),
    );
  } finally {
    uninstall();
  }
});

test("a newer typed Title keeps focus and its draft while delayed native zoom changes layout", async () => {
  let finish: (() => void) | undefined;
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (
      command === "plugin:window|set_background_color" ||
      command === "plugin:webview|set_webview_background_color"
    )
      return;
    if (command === "plugin:webview|set_webview_zoom")
      return new Promise<void>((resolve) => {
        finish = () => {
          resizeViewport((args as { value: number }).value >= 1.75);
          resolve();
        };
      });
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  render(<App />);
  const jump = await screen.findByRole("button", {
    name: "Search or jump to…",
  });
  jump.focus();
  const uninstall = installNativeZoomBridge();
  try {
    fireEvent.keyDown(jump, { key: "=", ctrlKey: true });
    // Queue the final target while native zoom is still pending.
    for (let step = 0; step < 4; step += 1)
      fireEvent.keyDown(jump, { key: "=", ctrlKey: true });
    fireEvent.click(sidebarNewTicket());
    const title = await screen.findByRole("textbox", { name: "Title" });
    title.focus();
    fireEvent.change(title, {
      target: { value: "Retain my responsive draft" },
    });
    await act(async () => finish?.());
    await act(async () => finish?.());
    expect(await screen.findByText("Zoom 200%")).toBeTruthy();
    expect(document.activeElement).toBe(title);
    expect((title as HTMLInputElement).value).toBe(
      "Retain my responsive draft",
    );
    fireEvent.keyDown(title, { key: "0", ctrlKey: true });
    await act(async () => finish?.());
    expect(await screen.findByText("Zoom 100%")).toBeTruthy();
    expect(document.activeElement).toBe(title);
    expect((title as HTMLInputElement).value).toBe(
      "Retain my responsive draft",
    );
  } finally {
    uninstall();
  }
});

test("New ticket keeps its closing render until the browser exit finishes, then reopens with a fresh draft", async () => {
  const user = userEvent.setup();
  const { finishExit, restore } = dialogAnimationSignals();
  try {
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "find_tickets") return [bulkTicket(1)];
      return bridgeDefault(command, args);
    });
    render(<App />);
    const trigger = await screen.findByRole("button", {
      name: "New ticket",
    });
    expect(
      bridge.invoke.mock.calls.some(([command]) => command === "search_tags"),
    ).toBe(false);
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog", { name: "New ticket" });
    const overlay = document.querySelector('[data-slot="dialog-overlay"]')!;
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(dialog.isConnected).toBe(true);
    expect(
      within(dialog).getByRole("textbox", { name: "Title", hidden: true }),
    ).toHaveProperty("value", "");
    finishExit(dialog);
    finishExit(overlay);
    await vi.waitFor(() => expect(dialog.isConnected).toBe(false));
    await vi.waitFor(() => expect(document.activeElement).toBe(trigger));
    await user.click(trigger);
    const reopened = await screen.findByRole("dialog", { name: "New ticket" });
    const title = within(reopened).getByRole("textbox", { name: "Title" });
    expect(title).toHaveProperty("value", "");
    await user.type(title, "Keep this draft");
    const closingOverlay = document.querySelector(
      '[data-slot="dialog-overlay"]',
    )!;
    await user.keyboard("{Escape}");
    expect(reopened.isConnected).toBe(true);
    finishExit(reopened);
    finishExit(closingOverlay);
    await vi.waitFor(() => expect(reopened.isConnected).toBe(false));
    await user.click(trigger);
    const retained = await screen.findByRole("dialog", { name: "New ticket" });
    expect(
      within(retained).getByRole("textbox", { name: "Title" }),
    ).toHaveProperty("value", "Keep this draft");
  } finally {
    restore();
  }
});

test("conditional History, Cleanup and Restore dialogs keep their owner through exit and restore focus", async () => {
  const user = userEvent.setup();
  const { finishExit, restore } = dialogAnimationSignals([
    "dialog-content",
    "dialog-overlay",
    "dropdown-menu-content",
  ]);
  const doc = {
    id: "presence-doc",
    title: "Presence reader",
    body: "Reader stays put",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  const file = {
    id: "presence-file",
    display_name: "kept.txt",
    original_filename: "kept.txt",
    kind: "local_snapshot",
    locator: "fixture/kept",
    size_bytes: 4,
  };
  const backup = "/tmp/lifecycle-backup.ticketd-backup";
  const summary = {
    last_change: null,
    tickets: 1,
    documents: 1,
    activities: 0,
    evidence: 0,
    projects: 0,
    plans: 0,
  };
  try {
    mockFileViewReads((command: string, args) => {
      if (command === "find_tickets") return [bulkTicket(1)];
      if (command === "recent_documents")
        return [{ id: doc.id, heading: doc.title }];
      if (command === "open_document" || command === "show_document")
        return doc;
      if (
        command === "document_tags" ||
        command === "record_versions" ||
        command === "attachment_cleanup_reviews"
      )
        return [];
      if (command === "document_version") return [doc.updated_at, false];
      if (command === "browse_attachments")
        return [attachmentBrowseFixture(file, "text")];
      if (command === "restore_points")
        return {
          points: [
            {
              path: backup,
              kind: "safety",
              saved_at: doc.updated_at,
              size_bytes: 1024,
              summary: null,
              problem: null,
            },
          ],
          total_bytes: 1024,
        };
      if (command === "inspect_backup")
        return {
          path: backup,
          current: summary,
          check: { status: "valid", format_version: 19, summary },
        };
      return bridgeDefault(command, args);
    }, bridge.invoke);
    render(<App />);
    await screen.findByRole("button", { name: /First/ });
    expect(
      bridge.invoke.mock.calls.some(([command]) =>
        [
          "record_versions",
          "attachment_cleanup_reviews",
          "inspect_backup",
        ].includes(command),
      ),
    ).toBe(false);
    await user.click(screen.getByRole("button", { name: "Documents" }));
    await user.click(await screen.findByRole("button", { name: doc.title }));
    const actions = await screen.findByRole("button", {
      name: "Document actions",
    });
    actions.focus();
    await user.keyboard("{Enter}");
    const historyItem = await screen.findByRole("menuitem", {
      name: "History…",
    });
    const historyMenu = screen.getByRole("menu");
    await user.click(historyItem);
    const history = await screen.findByRole("dialog", { name: "History" });
    await vi.waitFor(() =>
      expect(historyMenu.hasAttribute("inert")).toBe(true),
    );
    finishExit(historyMenu);
    await vi.waitFor(() => expect(historyMenu.isConnected).toBe(false));
    expect(history.contains(document.activeElement)).toBe(true);
    let overlay = document.querySelector('[data-slot="dialog-overlay"]')!;
    await user.keyboard("{Escape}");
    expect(history.isConnected).toBe(true);
    finishExit(history);
    finishExit(overlay);
    await vi.waitFor(() => expect(history.isConnected).toBe(false));
    await vi.waitFor(() => expect(document.activeElement).toBe(actions));
    await openFiles();
    for (const closing of document.querySelectorAll(
      '[data-slot="dialog-content"], [data-slot="dialog-overlay"]',
    ))
      finishExit(closing);
    await user.click(await screen.findByRole("radio", { name: "Recent" }));
    await screen.findByRole("button", { name: file.display_name });
    const more = screen.getByRole("button", { name: "More library actions" });
    more.focus();
    await user.keyboard("{Enter}");
    const cleanupItem = await screen.findByRole("menuitem", {
      name: /^Clean up unused files…/,
    });
    const cleanupMenu = screen.getByRole("menu");
    await user.click(cleanupItem);
    const cleanup = await screen.findByRole("dialog", {
      name: "Clean up unused files",
    });
    await vi.waitFor(() =>
      expect(cleanupMenu.hasAttribute("inert")).toBe(true),
    );
    finishExit(cleanupMenu);
    await vi.waitFor(() => expect(cleanupMenu.isConnected).toBe(false));
    expect(cleanup.contains(document.activeElement)).toBe(true);
    overlay = document.querySelector('[data-slot="dialog-overlay"]')!;
    await user.keyboard("{Escape}");
    expect(cleanup.isConnected).toBe(true);
    finishExit(cleanup);
    finishExit(overlay);
    await vi.waitFor(() => expect(cleanup.isConnected).toBe(false));
    await vi.waitFor(() => expect(document.activeElement).toBe(more));
    await user.click(screen.getByRole("button", { name: "Settings" }));
    await user.click(
      await screen.findByRole("button", { name: "Backups & export" }),
    );
    const review = await screen.findByRole("button", {
      name: /^Restore…/,
    });
    await user.click(review);
    const dialog = await screen.findByRole("dialog", {
      name: "Replace this Workspace?",
    });
    overlay = document.querySelector('[data-slot="dialog-overlay"]')!;
    await user.keyboard("{Escape}");
    expect(dialog.isConnected).toBe(true);
    finishExit(dialog);
    finishExit(overlay);
    await vi.waitFor(() => expect(dialog.isConnected).toBe(false));
    await vi.waitFor(() => expect(document.activeElement).toBe(review));
    expect(
      bridge.invoke.mock.calls.some(
        ([command]) => command === "restore_workspace",
      ),
    ).toBe(false);
  } finally {
    restore();
  }
});

test("Capture saves before its exit, retains the closing editor and reopens empty", async () => {
  const user = userEvent.setup();
  const { finishExit, restore } = dialogAnimationSignals();
  let saved: {
    id: string;
    title: string | null;
    body: string;
    created_at: string;
    updated_at: string;
    trashed: boolean;
  } | null = null;
  try {
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "find_tickets") return [bulkTicket(1)];
      if (command === "recent_documents")
        return saved
          ? [{ id: saved.id, heading: saved.title ?? "Captured thought" }]
          : [];
      if (command === "document_version" && saved)
        return [saved.updated_at, saved.trashed];
      if (command === "save_document") {
        saved = {
          id: "capture-presence",
          title: (args as { title: string | null }).title,
          body: (args as { body: string }).body,
          created_at: "2026-11-01T00:00:00Z",
          updated_at: "2026-11-01T00:00:00Z",
          trashed: false,
        };
        return saved;
      }
      return bridgeDefault(command, args);
    });
    render(<App />);
    await screen.findByRole("button", { name: /First/ });
    await user.keyboard("{Control>}{Shift>}n{/Shift}{/Control}");
    const dialog = await screen.findByRole("dialog", { name: "New Document" });
    await user.click(
      await within(dialog).findByRole("button", {
        name: "Edit Markdown source",
      }),
    );
    const source = within(dialog).getByRole("textbox", {
      name: "Your thought source",
    });
    fireEvent.change(source, {
      target: { value: "Retain this captured thought" },
    });
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await vi.waitFor(() =>
      expect(dialog.getAttribute("data-state")).toBe("closed"),
    );
    expect(dialog.isConnected).toBe(true);
    expect(source).toHaveProperty("value", "Retain this captured thought");
    expect(saved).toMatchObject({ body: "Retain this captured thought" });
    finishExit(dialog);
    await vi.waitFor(() => expect(dialog.isConnected).toBe(false));
    await user.keyboard("{Control>}{Shift>}n{/Shift}{/Control}");
    const reopened = await screen.findByRole("dialog", {
      name: "New Document",
    });
    const editor = await within(reopened).findByRole("textbox", {
      name: "Your thought rich text",
    });
    expect(editor.textContent?.replaceAll("\ufeff", "")).toBe("");
  } finally {
    restore();
  }
});

test("narrowing the window keeps Main Chat and the Artifact inspector usable alongside Navigation", async () => {
  await import("@/features/chats/ChatsView");
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "resize-chat", title: "Review the example" }),
        items: [
          {
            id: "sent-example",
            at: "2026-12-04T10:00:00Z",
            kind: "user",
            text: "Review this file",
            delivery: "delivered",
            attachments: [
              { id: "example", name: "example.html", media_type: "text/html" },
            ],
          },
        ],
      },
    ],
  });
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /^Review the example/ }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "example.html" }));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "example.html", selected: true }),
  ).toBeTruthy();

  // The WebView can flush a render between media-query change callbacks.
  viewportState.narrowViewport = true;
  for (const listener of [...viewportListeners]) act(listener);

  expect(
    screen.getByRole("region", { name: "Review the example" }),
  ).toBeTruthy();
  expect(
    within(panel).getByRole("tab", { name: "example.html", selected: true }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open navigation" }));
  const sheet = screen.getByRole("dialog", { name: "Navigation" });
  fireEvent.click(
    within(sheet).getByRole("button", { name: "Close navigation" }),
  );
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
  const restoredPanel = screen.getByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(restoredPanel).getByRole("tab", {
      name: "example.html",
      selected: true,
    }),
  ).toBeTruthy();
  expect(
    screen.getByRole("region", { name: "Review the example" }),
  ).toBeTruthy();
});

test("a responsive navigation sheet hands focus to the visible sidebar when its focused row unmounts", async () => {
  viewportState.narrowViewport = true;
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  const trigger = await screen.findByRole("button", {
    name: "Open navigation",
  });
  trigger.focus();
  fireEvent.click(trigger);
  const sheet = await screen.findByRole("dialog", { name: "Navigation" });
  within(sheet).getByRole("button", { name: "All tickets" }).focus();
  act(() => resizeViewport(false));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "All tickets" }),
    ),
  );
  act(() => resizeViewport(true));
  expect(screen.queryByRole("dialog", { name: "Navigation" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Open navigation" }),
  );
});

test("Settings navigation keeps visible focus through narrow and wide replacements", async () => {
  bridge.invoke.mockImplementation(bridgeDefault);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  const nav = await screen.findByRole("navigation", {
    name: "Settings sections",
  });
  fireEvent.click(
    within(nav).getByRole("button", { name: "Backups & export" }),
  );
  await screen.findByRole("heading", { name: "Backups & export" });
  within(nav).getByRole("button", { name: "Appearance" }).focus();
  act(() => resizeViewport(true));
  const trigger = screen.getByRole("button", {
    name: /^Backups & export, Settings sections/,
  });
  expect(document.activeElement).toBe(trigger);
  fireEvent.click(trigger);
  const firstSheet = await screen.findByRole("dialog", { name: "Settings" });
  fireEvent.click(
    within(firstSheet).getByRole("button", {
      name: "Close settings navigation",
    }),
  );
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
  fireEvent.click(trigger);
  const sheet = await screen.findByRole("dialog", { name: "Settings" });
  within(sheet).getByRole("button", { name: "Appearance" }).focus();
  act(() => resizeViewport(false));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Appearance" }),
    ),
  );
  expect(
    screen.getByRole("heading", { name: "Backups & export" }),
  ).toBeTruthy();
  act(() => resizeViewport(true));
  expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", {
      name: /^Backups & export, Settings sections/,
    }),
  );
});

test("a retained native 200% reload initializes the palette and Reset recovers even after an unobserved change", async () => {
  let actualZoom = 2;
  const dpr = vi
    .spyOn(window, "devicePixelRatio", "get")
    .mockImplementation(() => actualZoom * 2);
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "plugin:window|scale_factor") return 2;
    // The window check half a second after mount reads the window size; answer
    // with one in step with the page, so it does not try a repair.
    if (command === "plugin:window|inner_size")
      return {
        width: window.innerWidth * actualZoom * 2,
        height: window.innerHeight * actualZoom * 2,
      };
    if (command === "plugin:window|is_decorated") return true;
    if (command === "plugin:window|set_theme") return;
    if (command === "plugin:webview|set_webview_zoom") {
      actualZoom = (args as { value: number }).value;
      return;
    }
    if (
      command === "plugin:window|set_background_color" ||
      command === "plugin:webview|set_webview_background_color"
    )
      return;
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  const uninstall = installNativeZoomBridge();
  try {
    const first = render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    let filter = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(filter, { target: { value: "> Zoom out" } });
    await waitFor(() =>
      expect(
        screen.getByRole("option", { name: /Zoom out/ }).textContent,
      ).toContain("200%"),
    );
    fireEvent.keyDown(filter, { key: "Enter" });
    expect(await screen.findByText("Zoom 175%")).toBeTruthy();
    expect(actualZoom).toBe(1.75);
    first.unmount();
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    filter = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(filter, { target: { value: "> Reset zoom" } });
    await waitFor(() =>
      expect(
        screen.getByRole("option", { name: /Reset zoom/ }).textContent,
      ).toContain("175%"),
    );
    fireEvent.keyDown(filter, { key: "Enter" });
    expect(await screen.findByText("Zoom 100%")).toBeTruthy();
    expect(actualZoom).toBe(1);
    // A real Reset must issue native recovery even if the last confirmed value was 100%.
    actualZoom = 2;
    fireEvent.keyDown(document.body, { key: "0", ctrlKey: true });
    await waitFor(() => expect(actualZoom).toBe(1));
  } finally {
    uninstall();
    dpr.mockRestore();
    sessionStorage.clear();
  }
});

test("a failed native Reset at confirmed 100% retries recovery instead of becoming a no-op", async () => {
  let reject = true;
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "plugin:webview|set_webview_zoom" && reject)
      return Promise.reject(new Error("Native Reset rejected"));
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  render(<App />);
  await screen.findByRole("button", { name: "Settings" });
  const uninstall = installNativeZoomBridge();
  try {
    fireEvent.keyDown(document.body, { key: "0", ctrlKey: true });
    const failure = await screen.findByRole("alert");
    expect(failure.textContent).toContain("Couldn’t change zoom");
    reject = false;
    fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Zoom 100%")).toBeTruthy();
    expect(nativeZoomCalls()).toHaveLength(2);
  } finally {
    uninstall();
  }
});

test.each(["MacIntel", "Win32"])(
  "%s preserves intentional 200% on focus and repairs a genuine display-scale loss",
  async (platform) => {
    const platformStub = vi
      .spyOn(navigator, "platform", "get")
      .mockReturnValue(platform);
    let pageDpr = 4;
    const dpr = vi
      .spyOn(window, "devicePixelRatio", "get")
      .mockImplementation(() => pageDpr);
    const width = vi.spyOn(window, "innerWidth", "get").mockReturnValue(640);
    const height = vi.spyOn(window, "innerHeight", "get").mockReturnValue(400);
    bridge.invoke.mockImplementation((command: string, args: unknown) => {
      if (command === "plugin:window|scale_factor") return 2;
      if (command === "plugin:window|inner_size")
        return { width: 2560, height: 1600 };
      if (command === "plugin:window|is_maximized") return false;
      if (command === "plugin:window|is_decorated") return true;
      if (
        [
          "plugin:window|set_theme",
          "plugin:window|set_background_color",
          "plugin:webview|set_webview_background_color",
          "plugin:window|set_size",
        ].includes(command)
      )
        return;
      return bridgeDefault(
        command,
        args as Parameters<typeof bridgeDefault>[1],
      );
    });
    const uninstall = installNativeZoomBridge();
    try {
      // Keep the startup repair and both focus checks on the same clock.
      vi.useFakeTimers();
      render(<App />);
      await act(async () => {});
      expect(screen.getByRole("button", { name: "Settings" })).toBeTruthy();
      fireEvent.focus(window);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(
        bridge.invoke.mock.calls.filter(
          ([command]) => command === "plugin:window|set_size",
        ),
      ).toEqual([]);
      pageDpr = 2; // WebView2 lost display scale while the intentional zoom remains 200%.
      width.mockReturnValue(1280);
      height.mockReturnValue(800);
      fireEvent.focus(window);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(
        bridge.invoke.mock.calls
          .filter(([command]) => command === "plugin:window|set_size")
          .map(([, args]) => JSON.parse(JSON.stringify(args)) as unknown),
      ).toEqual([
        { label: "main", value: { Physical: { width: 2561, height: 1600 } } },
        { label: "main", value: { Physical: { width: 2560, height: 1600 } } },
      ]);
    } finally {
      uninstall();
      platformStub.mockRestore();
      dpr.mockRestore();
      width.mockRestore();
      height.mockRestore();
    }
  },
);

test("Settings Escape and palette Reset return to visible section navigation, and the search field gives way to its trigger", async () => {
  hideSetupChecklist();
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "check_cli") return healthyCli;
    if (
      command === "plugin:window|set_background_color" ||
      command === "plugin:webview|set_webview_background_color"
    )
      return;
    if (command === "plugin:webview|set_webview_zoom") {
      resizeViewport((args as { value: number }).value >= 1.75);
      return;
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  const nav = await screen.findByRole("navigation", {
    name: "Settings sections",
  });
  within(nav).getByRole("button", { name: "Appearance" }).focus();
  const uninstall = installNativeZoomBridge();
  try {
    for (let step = 0; step < 5; step += 1) {
      fireEvent.keyDown(document.activeElement!, { key: "=", ctrlKey: true });
      await act(async () => {});
    }
    expect(await screen.findByText("Zoom 200%")).toBeTruthy();
    const trigger = screen.getByRole("button", {
      name: /^Appearance, Settings sections/,
    });
    expect(document.activeElement).toBe(trigger);
    fireEvent.click(trigger);
    const sheet = await screen.findByRole("dialog", { name: "Settings" });
    fireEvent.keyDown(sheet, { key: "Escape" });
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    fireEvent.keyDown(trigger, { key: "k", ctrlKey: true });
    const filter = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    fireEvent.change(filter, { target: { value: "> Reset zoom" } });
    fireEvent.keyDown(filter, { key: "Enter" });
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Appearance" }),
      ),
    );
    const search = await screen.findByRole("searchbox", {
      name: "Search settings",
    });
    search.focus();
    fireEvent.change(search, {
      target: { value: "retain this settings query" },
    });
    // The field lives in the nav, which narrow widths fold into the sheet:
    // focus follows to the sections trigger, and the query stays.
    act(() => resizeViewport(true));
    const searchTrigger = screen.getByRole("button", {
      name: /^Search, Settings sections/,
    });
    expect(document.activeElement).toBe(searchTrigger);
    act(() => resizeViewport(false));
    expect(
      screen.getByRole("searchbox", { name: "Search settings" }),
    ).toHaveProperty("value", "retain this settings query");
  } finally {
    uninstall();
  }
});

test("zoom keys wait for retained native scale and keep the latest Reset while initialization is pending", async ({
  onTestFinished,
}) => {
  // The background size check also reads the scale and can race initialization.
  const watcher = vi
    .spyOn(webviewScale, "keepWebviewInStep")
    .mockReturnValue(undefined);
  onTestFinished(() => watcher.mockRestore());
  let finishScale: ((scale: number) => void) | undefined;
  let actualZoom = 2;
  const dpr = vi
    .spyOn(window, "devicePixelRatio", "get")
    .mockImplementation(() => actualZoom * 2);
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "plugin:window|scale_factor")
      return new Promise<number>((resolve) => {
        finishScale = resolve;
      });
    if (command === "plugin:window|is_decorated") return true;
    if (
      [
        "plugin:window|set_theme",
        "plugin:window|set_background_color",
        "plugin:webview|set_webview_background_color",
      ].includes(command)
    )
      return;
    if (command === "plugin:webview|set_webview_zoom") {
      actualZoom = (args as { value: number }).value;
      return;
    }
    return bridgeDefault(command, args as Parameters<typeof bridgeDefault>[1]);
  });
  const uninstall = installNativeZoomBridge();
  try {
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    fireEvent.keyDown(document.body, { key: "-", ctrlKey: true });
    fireEvent.keyDown(document.body, { key: "-", ctrlKey: true });
    fireEvent.keyDown(document.body, { key: "0", ctrlKey: true });
    expect(nativeZoomCalls()).toHaveLength(0);
    await act(async () => finishScale?.(2));
    expect(await screen.findByText("Zoom 100%")).toBeTruthy();
    expect(actualZoom).toBe(1);
    expect(nativeZoomCalls().map(([, args]) => args)).toEqual([
      { label: "main", value: 1.75 },
      { label: "main", value: 1 },
    ]);
    // Following the retained 200% read, the next step starts from the confirmed Reset.
    fireEvent.keyDown(document.body, { key: "=", ctrlKey: true });
    expect(await screen.findByText("Zoom 110%")).toBeTruthy();
  } finally {
    uninstall();
    dpr.mockRestore();
  }
});

test("Document History keeps an unconfirmed restore private and retries the same request", async () => {
  const user = userEvent.setup();
  const doc = {
    id: "restore-history-doc",
    title: "Restore history reader",
    body: "Current paragraph",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  const requests: unknown[] = [];
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "recent_documents")
      return [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") return doc;
    if (command === "document_tags") return [];
    if (command === "document_version") return [doc.updated_at, false];
    if (command === "record_versions")
      return [
        {
          id: "old",
          timestamp: doc.updated_at,
          device: "Studio desktop",
          changed: ["body"],
        },
      ];
    if (command === "record_version")
      return {
        fields: [
          { field: "body", value: "Earlier paragraph", current: doc.body },
        ],
      };
    if (command === "restore_record_version") {
      requests.push(args);
      if (requests.length === 1)
        throw new Error("Synthetic restore failed: /private/workspace.sqlite");
      doc.body = "Earlier paragraph";
      return null;
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  const actions = screen.getByRole("button", { name: "Document actions" });
  actions.focus();
  await user.keyboard("{Enter}");
  await user.click(await screen.findByRole("menuitem", { name: "History…" }));
  const history = await screen.findByRole("dialog", { name: "History" });
  await within(history).findByText("Earlier");
  await user.click(within(history).getByRole("button", { name: "Restore" }));
  const alert = await within(history).findByRole("alert");
  expect(alert.textContent).toContain("The result couldn't be confirmed");
  expect(alert.textContent).not.toContain("nothing changed");
  expect(within(history).queryByText(/Synthetic restore failed/)).toBeNull();
  expect(
    within(history)
      .getByRole("button", { name: /Studio desktop/ })
      .getAttribute("aria-current"),
  ).toBe("true");
  await user.click(within(alert).getByRole("button", { name: "Details" }));
  expect(await screen.findByText(/Synthetic restore failed/)).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.getByRole("dialog", { name: "History" })).toBe(history);
  await user.click(within(alert).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "History" })).toBeNull(),
  );
  expect(requests).toHaveLength(2);
  expect(requests[1]).toEqual(requests[0]);
  await vi.waitFor(() => expect(document.activeElement).toBe(actions));
  expect(doc.body).toBe("Earlier paragraph");
});
