// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TranscriptMarkdown } from "@/features/chats/ChatMarkdown";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { TicketMarkdown } from "@/features/tickets/TicketMarkdown";
import {
  WebLinkNavigationProvider,
  formatWebLinkHost,
  isHttpWebUrl,
  isLocalhostUrl,
  resolveWebLinkAction,
} from "@/features/tabs/web-link-routing";
import { workspaceClient } from "@/lib/api/workspace";
import { loadPreferences, setPreference } from "@/lib/preferences";
import { TestReads } from "@/lib/workspace-reads/testing";

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(async (command: string) => {
    if (command === "browser_is_supported") return true;
    return undefined;
  }),
  convertFileSrc: (path: string, protocol: string) => `${protocol}://${path}`,
}));

vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: {
    openLink: vi.fn(async () => {}),
  },
}));
vi.mock("mermaid", () => ({
  default: {
    initialize: vi.fn(),
    render: vi.fn(async () => ({ svg: "<svg></svg>" })),
  },
}));

Object.defineProperty(window, "matchMedia", {
  configurable: true,
  value: () => ({
    matches: false,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }),
});

beforeEach(() => {
  localStorage.clear();
  bridge.invoke.mockReset();
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "browser_is_supported") return true;
    return undefined;
  });
  vi.mocked(workspaceClient.openLink).mockReset();
  vi.mocked(workspaceClient.openLink).mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("web link routing policy", () => {
  test("ignores non-http(s) URLs including ticketd internal links", () => {
    for (const url of [
      "ticketd://ticket/T-UB769",
      "ticketd://plan/plan-1",
      "ticketd://document/doc-1",
      "ticketd://attachment/att-1/ver-1",
      "ticketd:T-UB769",
      "mailto:dev@example.com",
      "javascript:alert(1)",
      "not-a-url",
    ]) {
      expect(isHttpWebUrl(url)).toBe(false);
      expect(
        resolveWebLinkAction({
          url,
          metaOrCtrlKey: false,
          isAgentMessage: true,
          browserSupported: true,
          preference: "ask",
          hasMainObject: true,
        }),
      ).toBe("ignore");
    }
  });

  test("identifies localhost URLs and formats host labels", () => {
    expect(isLocalhostUrl("http://localhost:5174/settings")).toBe(true);
    expect(isLocalhostUrl("https://localhost/")).toBe(true);
    expect(isLocalhostUrl("http://127.0.0.1:3000/api")).toBe(true);
    expect(isLocalhostUrl("http://[::1]:8080/")).toBe(true);
    expect(isLocalhostUrl("http://app.localhost:5173/")).toBe(true);

    expect(isLocalhostUrl("https://vite.dev/guide")).toBe(false);
    expect(isLocalhostUrl("https://localhost.example.com/")).toBe(false);
    expect(isLocalhostUrl("http://127.0.0.2:3000/")).toBe(false);
    expect(isLocalhostUrl("ticketd://localhost")).toBe(false);

    expect(formatWebLinkHost("https://www.vite.dev/guide/env")).toBe(
      "vite.dev",
    );
    expect(formatWebLinkHost("http://localhost:5174/settings")).toBe(
      "localhost:5174",
    );
  });

  test("applies precedence for Linux, ⌘-click, ordinary pages, agent localhost, and preference", () => {
    const base = {
      url: "https://vite.dev/guide",
      metaOrCtrlKey: false,
      isAgentMessage: false,
      browserSupported: true,
      preference: "ask" as const,
      hasMainObject: true,
    };

    expect(resolveWebLinkAction(base)).toBe("ask");
    expect(resolveWebLinkAction({ ...base, preference: "in-app" })).toBe(
      "open-in-app",
    );
    expect(resolveWebLinkAction({ ...base, preference: "external" })).toBe(
      "open-external",
    );

    // ⌘-click always opens externally.
    expect(
      resolveWebLinkAction({
        ...base,
        url: "http://localhost:5174",
        isAgentMessage: true,
        preference: "in-app",
        metaOrCtrlKey: true,
      }),
    ).toBe("open-external");

    // Linux always opens externally.
    expect(
      resolveWebLinkAction({
        ...base,
        url: "http://localhost:5174",
        isAgentMessage: true,
        preference: "in-app",
        browserSupported: false,
      }),
    ).toBe("open-external");

    // Ordinary pages (Documents library, Settings) always open externally.
    expect(
      resolveWebLinkAction({
        ...base,
        preference: "in-app",
        hasMainObject: false,
      }),
    ).toBe("open-external");

    // Agent-shared localhost opens directly in ticketd on supported systems.
    expect(
      resolveWebLinkAction({
        ...base,
        url: "http://localhost:5174",
        isAgentMessage: true,
        preference: "ask",
      }),
    ).toBe("open-in-app");

    // Non-agent localhost still follows the preference.
    expect(
      resolveWebLinkAction({
        ...base,
        url: "http://localhost:5174",
        isAgentMessage: false,
        preference: "ask",
      }),
    ).toBe("ask");
  });
});

describe("web link choice menu and preference persistence", () => {
  test("plain click prompts with Always do this unchecked; choosing without checking leaves ask intact", async () => {
    const onOpenInApp = vi.fn();
    render(
      <WebLinkNavigationProvider onOpenInApp={onOpenInApp} browserSupported>
        <MarkdownDocument source="Read [Vite env docs](https://vite.dev/guide/env-and-mode)." />
      </WebLinkNavigationProvider>,
    );

    const link = screen.getByRole("link", { name: "Vite env docs" });
    fireEvent.click(link);

    const menu = await screen.findByRole("menu", { name: "Open vite.dev" });
    expect(within(menu).getByText("vite.dev")).toBeTruthy();
    const always = within(menu).getByRole("menuitemcheckbox", {
      name: "Always do this",
    });
    expect(always.getAttribute("aria-checked")).toBe("false");

    fireEvent.click(
      within(menu).getByRole("menuitem", { name: "Open in ticketd" }),
    );
    await waitFor(() =>
      expect(onOpenInApp).toHaveBeenCalledWith(
        "https://vite.dev/guide/env-and-mode",
      ),
    );
    expect(loadPreferences().browserOpenLinks).toBe("ask");

    // Second click still prompts and can choose the system browser.
    fireEvent.click(link);
    const secondMenu = await screen.findByRole("menu", {
      name: "Open vite.dev",
    });
    fireEvent.click(
      within(secondMenu).getByRole("menuitem", {
        name: "Open in your browser",
      }),
    );
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("browser_open_external_url", {
        url: "https://vite.dev/guide/env-and-mode",
      }),
    );
    expect(loadPreferences().browserOpenLinks).toBe("ask");
  });

  test("Always do this remembers in-app or external and bypasses prompt until changed", async () => {
    const onOpenInApp = vi.fn();
    render(
      <WebLinkNavigationProvider onOpenInApp={onOpenInApp} browserSupported>
        <MarkdownDocument source="See [Vite](https://vite.dev/guide)." />
      </WebLinkNavigationProvider>,
    );

    const link = screen.getByRole("link", { name: "Vite" });
    fireEvent.click(link);
    const menu = await screen.findByRole("menu", { name: "Open vite.dev" });
    const always = within(menu).getByRole("menuitemcheckbox", {
      name: "Always do this",
    });
    fireEvent.click(always);
    expect(always.getAttribute("aria-checked")).toBe("true");

    fireEvent.click(
      within(menu).getByRole("menuitem", { name: "Open in ticketd" }),
    );
    expect(loadPreferences().browserOpenLinks).toBe("in-app");
    await waitFor(() =>
      expect(onOpenInApp).toHaveBeenCalledWith("https://vite.dev/guide"),
    );

    // Next click bypasses the prompt.
    fireEvent.click(link);
    expect(screen.queryByRole("menu", { name: "Open vite.dev" })).toBeNull();
    await waitFor(() => expect(onOpenInApp).toHaveBeenCalledTimes(2));

    // Changing preference to external bypasses the prompt and opens externally.
    setPreference("browserOpenLinks", "external");
    fireEvent.click(link);
    expect(screen.queryByRole("menu", { name: "Open vite.dev" })).toBeNull();
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("browser_open_external_url", {
        url: "https://vite.dev/guide",
      }),
    );

    // Changing back to ask restores the prompt with Always do this unchecked.
    setPreference("browserOpenLinks", "ask");
    fireEvent.click(link);
    const reopened = await screen.findByRole("menu", {
      name: "Open vite.dev",
    });
    expect(
      within(reopened)
        .getByRole("menuitemcheckbox", { name: "Always do this" })
        .getAttribute("aria-checked"),
    ).toBe("false");
  });

  test("⌘-click and Ctrl-click always open externally even when in-app or agent localhost", async () => {
    setPreference("browserOpenLinks", "in-app");
    const onOpenInApp = vi.fn();
    render(
      <WebLinkNavigationProvider onOpenInApp={onOpenInApp} browserSupported>
        <TranscriptMarkdown source="App at [dev server](http://localhost:5174/settings)." />
      </WebLinkNavigationProvider>,
    );

    const link = screen.getByRole("link", { name: "dev server" });
    fireEvent.click(link, { metaKey: true });
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("browser_open_external_url", {
        url: "http://localhost:5174/settings",
      }),
    );
    expect(onOpenInApp).not.toHaveBeenCalled();

    fireEvent.click(link, { ctrlKey: true });
    await waitFor(() => expect(bridge.invoke).toHaveBeenCalledTimes(2));
    expect(onOpenInApp).not.toHaveBeenCalled();
  });

  test("agent-shared localhost opens directly in ticketd; Linux opens externally", async () => {
    const onOpenInApp = vi.fn();
    const { rerender } = render(
      <WebLinkNavigationProvider onOpenInApp={onOpenInApp} browserSupported>
        <TranscriptMarkdown source="Preview at [localhost](http://localhost:5174) or [loopback](http://127.0.0.1:3000)." />
      </WebLinkNavigationProvider>,
    );

    fireEvent.click(screen.getByRole("link", { name: "localhost" }));
    await waitFor(() =>
      expect(onOpenInApp).toHaveBeenCalledWith("http://localhost:5174"),
    );
    expect(screen.queryByRole("menu")).toBeNull();

    fireEvent.click(screen.getByRole("link", { name: "loopback" }));
    await waitFor(() =>
      expect(onOpenInApp).toHaveBeenCalledWith("http://127.0.0.1:3000"),
    );

    // On Linux, even agent-shared localhost and in-app preference open externally.
    setPreference("browserOpenLinks", "in-app");
    rerender(
      <WebLinkNavigationProvider
        onOpenInApp={onOpenInApp}
        browserSupported={false}
      >
        <TranscriptMarkdown source="Preview at [localhost](http://localhost:5174)." />
      </WebLinkNavigationProvider>,
    );

    fireEvent.click(screen.getByRole("link", { name: "localhost" }));
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("browser_open_external_url", {
        url: "http://localhost:5174",
      }),
    );
    expect(onOpenInApp).toHaveBeenCalledTimes(2);
  });

  test("in-panel record tab links stay with the current main object, while ordinary Documents library opens externally", async () => {
    setPreference("browserOpenLinks", "in-app");
    const openInCurrentMainObject = vi.fn();
    const { unmount } = render(
      <WebLinkNavigationProvider
        onOpenInApp={openInCurrentMainObject}
        browserSupported
      >
        {/* Simulated narrow Ticket record tab inside the current main object's Tabs panel */}
        <TicketMarkdown
          content="Check [API docs](https://docs.example.com/v2)."
          select={undefined}
        />
      </WebLinkNavigationProvider>,
    );

    fireEvent.click(screen.getByRole("link", { name: "API docs" }));
    await waitFor(() =>
      expect(openInCurrentMainObject).toHaveBeenCalledWith(
        "https://docs.example.com/v2",
      ),
    );
    unmount();

    // Ordinary Documents library has no WebLinkNavigationProvider -> opens externally without prompt.
    setPreference("browserOpenLinks", "ask");
    render(
      <MarkdownDocument source="Reference [RFC](https://example.org/spec)." />,
    );
    fireEvent.click(screen.getByRole("link", { name: "RFC" }));
    expect(screen.queryByRole("menu")).toBeNull();
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("browser_open_external_url", {
        url: "https://example.org/spec",
      }),
    );
  });

  test("falls back to workspaceClient.openLink when browser_open_external_url rejects for https", async () => {
    bridge.invoke.mockRejectedValueOnce(new Error("command unavailable"));
    render(
      <MarkdownDocument source="Read [Docs](https://example.com/fallback)." />,
    );

    fireEvent.click(screen.getByRole("link", { name: "Docs" }));
    await waitFor(() =>
      expect(workspaceClient.openLink).toHaveBeenCalledWith(
        "https://example.com/fallback",
      ),
    );
  });

  test("internal ticketd:// references remain untouched by web link routing", () => {
    const onOpenInApp = vi.fn();
    const openDoc = vi.fn();
    const openPlan = vi.fn();
    const openTicket = vi.fn();

    render(
      <TestReads>
        <WebLinkNavigationProvider onOpenInApp={onOpenInApp} browserSupported>
          <DocumentNavigation.Provider value={openDoc}>
            <PlanNavigation.Provider value={openPlan}>
              <MarkdownDocument
                source="[Spec](ticketd://document/doc-1) · [Roadmap](ticketd://plan/plan-1)"
                select={openTicket}
              />
            </PlanNavigation.Provider>
          </DocumentNavigation.Provider>
        </WebLinkNavigationProvider>
      </TestReads>,
    );

    fireEvent.click(screen.getByRole("button", { name: "Spec" }));
    fireEvent.click(screen.getByRole("button", { name: "Roadmap" }));

    expect(openDoc).toHaveBeenCalledWith("doc-1");
    expect(openPlan).toHaveBeenCalledWith("plan-1");
    expect(onOpenInApp).not.toHaveBeenCalled();
    expect(bridge.invoke).not.toHaveBeenCalledWith(
      "browser_open_external_url",
      expect.anything(),
    );
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("right-click menu inside a supported main object offers Open in ticketd and Open in your browser", async () => {
    const onOpenInApp = vi.fn();
    render(
      <WebLinkNavigationProvider onOpenInApp={onOpenInApp} browserSupported>
        <MarkdownDocument source="Visit [Vite](https://vite.dev)." />
      </WebLinkNavigationProvider>,
    );

    fireEvent.contextMenu(screen.getByRole("link", { name: "Vite" }));
    const items = await screen.findAllByRole("menuitem");
    expect(items.map((item) => item.textContent)).toEqual([
      "Open in ticketd",
      "Open in your browser",
      "Copy link address",
    ]);

    fireEvent.click(screen.getByRole("menuitem", { name: "Open in ticketd" }));
    await waitFor(() =>
      expect(onOpenInApp).toHaveBeenCalledWith("https://vite.dev"),
    );
  });
});
