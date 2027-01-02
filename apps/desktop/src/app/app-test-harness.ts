import { createElement } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import {
  afterEach,
  beforeAll,
  beforeEach,
  expect,
  onTestFinished,
  vi,
} from "vitest";
import { App } from "@/app/App";
import * as navigation from "@/app/navigation";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { clearWorkspaceFailure } from "@/lib/workspace-state";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
// The views App loads on first visit, loaded up front so a visit renders at once.
import "@/features/documents/ContextGraph";
import "@/features/documents/WorkspaceGraph";
import "@/features/attachments/AttachmentLibrary";
import "@/features/automations/AutomationsView";
import {
  bridge,
  graphAvailability,
  syncPush,
  viewportListeners,
  viewportState,
} from "./app-test-mocks";

export {
  bridge,
  graphAvailability,
  syncPush,
  viewportListeners,
  viewportState,
};

export function resizeViewport(narrow: boolean) {
  viewportState.narrowViewport = narrow;
  viewportListeners.forEach((listener) => listener());
}

class ResizeObserverStub {
  constructor(private callback: ResizeObserverCallback) {}
  // The Tickets workspace stacks its panes when the content panel is narrow.
  observe(target: Element) {
    if (
      viewportState.ticketListWidth !== null &&
      target.classList.contains("ticket-rows")
    )
      this.callback(
        [
          {
            contentRect: { width: viewportState.ticketListWidth },
          } as ResizeObserverEntry,
        ],
        this as unknown as ResizeObserver,
      );
    if (
      (viewportState.narrowViewport || viewportState.workspaceWidth !== null) &&
      target.classList.contains("plan-workspace")
    )
      this.callback(
        [
          {
            contentRect: { width: viewportState.workspaceWidth ?? 500 },
          } as ResizeObserverEntry,
        ],
        this as unknown as ResizeObserver,
      );
    if (target.classList.contains("chat-layout")) {
      this.callback(
        [
          {
            contentRect: {
              width: viewportState.narrowViewport
                ? 500
                : (viewportState.workspaceWidth ?? 1200),
            },
          } as ResizeObserverEntry,
        ],
        this as unknown as ResizeObserver,
      );
    }
  }
  unobserve() {}
  disconnect() {}
}

/** Installs jsdom stubs and per-test lifecycle hooks shared by all App integration test suites. */
export function setupAppTestLifecycle({
  preload = true,
}: { preload?: boolean } = {}) {
  window.ResizeObserver = ResizeObserverStub;
  Element.prototype.scrollIntoView = () => {};
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    value: () => ({
      matches: viewportState.narrowViewport,
      addEventListener(_event: string, listener: () => void) {
        viewportListeners.add(listener);
      },
      removeEventListener(_event: string, listener: () => void) {
        viewportListeners.delete(listener);
      },
    }),
  });

  beforeAll(async () => {
    if (preload) {
      await preloadAllLazyViews();
      const editor = await import("@/features/markdown/MarkdownEditor");
      await editor.LazySourceEditor.preload();
    }
  });

  beforeEach(() => {
    graphAvailability.workspaceGraphEnabled = false;
    // Most Documents tests browse the Recent list; Current work has its own tests.
    localStorage.setItem(
      "ticketd.preferences",
      JSON.stringify({ documentsView: "recent" }),
    );
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    bridge.invoke.mockReset();
    localStorage.clear();
    sessionStorage.clear();
    viewportState.narrowViewport = false;
    viewportState.ticketListWidth = null;
    viewportState.workspaceWidth = null;
    clearWorkspaceFailure();
    // A command no fake answers means the bridge contract moved under the test.
    const unknown = unknownCommands.splice(0);
    expect(unknown).toEqual([]);
  });
}

/** Settings opens on Set up ticketd until it is hidden: tests about other pages hide it. */
export function hideSetupChecklist() {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ documentsView: "recent", setupHidden: true }),
  );
}

/** A command line that is set up, so no page needs the person when Settings opens. */
export const healthyCli = {
  found: true,
  on_path: true,
  path: "/usr/local/bin/ticketd",
  version: "0.1.0",
  version_matches: true,
  workspace_path: "/w",
  workspace_matches: true,
  app_version: "0.1.0",
  app_workspace_path: "/w",
  suggested_directory: "~/.local/bin",
};

export const withHealthyCli: typeof bridgeDefault = (command, args) =>
  command === "check_cli" ? healthyCli : bridgeDefault(command, args);

/** The sidebar's New ticket button; an empty list may offer its own New ticket too. */
export const sidebarNewTicket = () =>
  screen.getAllByRole("button", { name: "New ticket" })[0]!;

/** One click opens New ticket (shell SH-11: it was a two-click menu). */
export async function openNewTicket(trigger = sidebarNewTicket()) {
  fireEvent.click(trigger);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

export const bulkTicket = (index: number, overrides = {}) => ({
  id: String(index),
  reference: `T-KQ${index}`,
  title: ["First", "Second", "Third"][index - 1],
  body: "",
  status: "Todo",
  trashed: false,
  tags: [] as string[],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  prerequisites: [],
  parent: null,
  children: [],
  ...overrides,
});

/** Use the tag name as its synthetic ID so ticket rows can keep their display names. */
export function tagVocabularyFixture(...names: string[]) {
  return {
    groups: [],
    tags: names.map((name) => ({ id: name, name, group_id: null })),
    read_only: false,
  };
}

export function openMenu(name: string) {
  fireEvent.keyDown(screen.getByRole("button", { name }), { key: "Enter" });
}

export async function chooseTicketAction(name: string, scope?: HTMLElement) {
  const trigger = scope
    ? within(scope).getByRole("button", { name: "Ticket actions" })
    : screen.getByRole("button", { name: "Ticket actions" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  if (vi.isFakeTimers()) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  }
  const item =
    screen.queryByRole("menuitem", { name }) ??
    (await screen.findByRole("menuitem", { name }));
  fireEvent.click(item);
  if (vi.isFakeTimers()) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  }
}

export async function renderBulk(handlers: Record<string, unknown>) {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    const handler = handlers[command];
    if (typeof handler === "function") return handler(args);
    if (
      command === "count_tickets" ||
      command === "attachment_workspace_id" ||
      command === "board_status_layout"
    )
      return handler ?? bridgeDefault(command);
    return handler ?? [];
  });
  render(createElement(App));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

export const zeroCounts = {
  total: 0,
  todo: 0,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};

/** Counts as the core reports them, with `total` summed over the statuses. */
export const counted = (counts: Partial<typeof zeroCounts>) => {
  const merged = { ...zeroCounts, ...counts, total: 0 };
  merged.total =
    merged.todo +
    merged.in_progress +
    merged.in_review +
    merged.done +
    merged.canceled +
    merged.duplicate;
  return merged;
};

export function paletteTickets(prefix = "KQ", status = "Todo") {
  const tickets = [
    bulkTicket(1, {
      title: "Open Ticket",
      id: prefix === "KQ" ? "1" : `${prefix}1`,
      reference: `T-${prefix}1`,
    }),
    bulkTicket(2, {
      title: "Focused Ticket",
      status,
      duplicate_of: status === "Duplicate" ? `T-${prefix}1` : null,
      id: prefix === "KQ" ? "2" : `${prefix}2`,
      reference: `T-${prefix}2`,
    }),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args?: { reference?: string; id?: string }) => {
      if (command === "find_tickets") return tickets;
      if (command === "show_ticket")
        return tickets.find((ticket) => ticket.reference === args?.reference);
      return bridgeDefault(command, args);
    },
  );
  return tickets;
}

export function installNativeZoomBridge() {
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    configurable: true,
    value: {
      invoke: (command: string, args: unknown) => bridge.invoke(command, args),
      metadata: {
        currentWindow: { label: "main" },
        currentWebview: { label: "main" },
      },
    },
  });
  return () => Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
}

export const nativeZoomCalls = () =>
  bridge.invoke.mock.calls.filter(
    ([command]) => command === "plugin:webview|set_webview_zoom",
  );

export function dialogAnimationSignals(
  slots = ["dialog-content", "dialog-overlay"],
) {
  vi.stubGlobal("CSS", { escape: (value: string) => value });
  const actualStyle = window.getComputedStyle;
  // jsdom has no CSS animation engine. Supply only its live animation-name
  // signal to Radix; the assertions below concern draft, presence and focus.
  const style = vi
    .spyOn(window, "getComputedStyle")
    .mockImplementation((element, pseudo) => {
      const native = actualStyle(element, pseudo);
      if (!slots.includes(element.getAttribute("data-slot") ?? ""))
        return native;
      return new Proxy(native, {
        get(target, key) {
          if (key === "animationName")
            return element.getAttribute("data-state") === "open"
              ? "test-enter"
              : "test-exit";
          const value: unknown = Reflect.get(target, key, target);
          return typeof value === "function" ? value.bind(target) : value;
        },
      });
    });
  const finishExit = (element: Element) => {
    const event = new Event("animationend", { bubbles: true });
    Object.defineProperty(event, "animationName", { value: "test-exit" });
    fireEvent(element, event);
  };
  return {
    finishExit,
    restore: () => {
      style.mockRestore();
      vi.unstubAllGlobals();
    },
  };
}

export const projectForRemote = {
  id: "project-remote",
  name: "API repo",
  path: "/work/api",
  paths: ["/work/api"],
};

export const altBack = { key: "ArrowLeft", altKey: true };
export const altForward = { key: "ArrowRight", altKey: true };

export async function findChatContextTrigger(
  scope?: HTMLElement,
): Promise<HTMLElement> {
  return waitFor(() => {
    const candidates = [
      ...(scope ?? document).querySelectorAll<HTMLElement>(
        "[data-details-toggle]",
      ),
    ];
    const trigger = candidates.find((element) => !element.closest("[hidden]"));
    if (!trigger) throw new Error("Missing [data-details-toggle] trigger");
    return trigger;
  });
}

export async function openChatContext(
  scope?: HTMLElement,
): Promise<HTMLElement> {
  const trigger = await findChatContextTrigger(scope);
  if (trigger.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(trigger);
  }
  const details = await waitFor(() => {
    const element =
      screen.queryByRole("dialog", { name: "Details" }) ??
      screen.queryByRole("complementary", { name: "Chat details" });
    if (!element) throw new Error("Missing Details container");
    return element;
  });
  const contextToggle = within(details).queryByRole("button", {
    name: "Context",
  });
  if (contextToggle && contextToggle.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(contextToggle);
  }
  return details;
}

export async function openLinkedTicketFromHeader(
  reference: string,
  title: string,
  scope?: HTMLElement,
): Promise<HTMLElement> {
  const trigger = await findChatContextTrigger(scope);
  const details = await openChatContext(scope);
  fireEvent.click(
    within(details).getByRole("button", { name: `Open ${reference} ${title}` }),
  );
  return trigger;
}

/** The unscoped graph no longer has a sidebar entry. Exercise its existing navigation route. */
export function setupWorkspaceGraph() {
  graphAvailability.workspaceGraphEnabled = true;
  const routes = vi.spyOn(navigation, "useNavigation");
  onTestFinished(() => routes.mockRestore());
  return async () => {
    if (!routes.mock.calls.length)
      await screen.findByRole("link", { name: "Skip to content" });
    const last = routes.mock.results.at(-1);
    if (last?.type !== "return")
      throw new Error("Render App before opening the graph");
    act(() => last.value.openGraph(navigation.WORKSPACE_GRAPH));
  };
}

/** Open Files from the command palette. */
export async function openFiles() {
  // Wait for WorkspaceReads to finish the initial token check before opening the palette.
  // Skip findByRole when already mounted: RTL's asyncWrapper awaits setTimeout(0),
  // which stalls under vi.useFakeTimers().
  if (!screen.queryByRole("link", { name: "Skip to content" })) {
    await screen.findByRole("link", { name: "Skip to content" });
  }
  const mac = window.navigator.platform.startsWith("Mac");
  await act(async () => {
    fireEvent.keyDown(document.body, {
      key: "k",
      ...(mac ? { metaKey: true } : { ctrlKey: true }),
    });
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("option", { name: "Files" }));
  });
}

/** The Files page is the one on screen. A hidden page is not counted. */
export function filesShown() {
  return screen.queryByRole("heading", { name: "Files" }) !== null;
}
