// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type HarnessOptions,
} from "@/features/chats/client";
import { CodexInstallation } from "@/features/settings/pages/CodexInstallation";
import {
  createMockChatClient,
  HARNESS_OPTIONS,
  type MockChatClient,
} from "@/features/chats/mock-client";
import { rememberPick } from "@/features/chats/harness-selection";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { useChatFeature } from "@/features/chats/use-chats";
import { SettingsNav } from "@/features/settings/SettingsNav";
import { harnessStore } from "@/features/chats/harness-store";
import { SettingsView } from "@/features/settings/SettingsView";
import { SettingsStateProvider } from "@/features/settings/settings-state";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { cliClient } from "@/lib/api/cli";
import { TestReads } from "@/lib/workspace-reads/testing";
import { notificationClient } from "@/lib/api/notifications";
import { sourcesClient } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { deferred } from "@/lib/workspace-reads/test-support";

test("Codex tracking recovers on refocus and registers changes during a failed request", async () => {
  const first = deferred<never>();
  const track = vi
    .fn()
    .mockReturnValueOnce(first.promise)
    .mockRejectedValueOnce(new Error("unavailable"))
    .mockRejectedValueOnce(new Error("unavailable"))
    .mockResolvedValue([]);
  const store = harnessStore({
    ...createMockChatClient(),
    trackCodexAccounts: track,
  });
  const unsubscribe = store.subscribe(() => {});
  const closeWork = store.trackAccounts(["work"]);
  await waitFor(() => expect(track).toHaveBeenNthCalledWith(1, ["work"]));
  closeWork();
  const closePersonal = store.trackAccounts(["personal"]);
  first.reject(new Error("unavailable"));
  await waitFor(() => expect(track).toHaveBeenCalledTimes(3));
  expect(track).toHaveBeenNthCalledWith(2, ["personal"]);
  fireEvent.focus(window);
  await waitFor(() => expect(track).toHaveBeenNthCalledWith(4, ["personal"]));
  closePersonal();
  await waitFor(() => expect(track).toHaveBeenNthCalledWith(5, []));
  unsubscribe();
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockResolvedValue(null),
  Channel: class {
    onmessage?: (value: unknown) => void;
  },
}));
vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: { openLink: vi.fn(), info: vi.fn() },
}));
vi.mock("@/lib/api/cli", () => ({
  cliClient: { check: vi.fn().mockRejectedValue(new Error("no")) },
}));
vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { list: vi.fn().mockRejectedValue(new Error("no")) },
}));
vi.mock("@/lib/api/sources", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/sources")>()),
  sourcesClient: { list: vi.fn().mockResolvedValue([]) },
}));
vi.mock("@/lib/api/notifications", () => ({
  notificationClient: { permission: vi.fn(), notify: vi.fn() },
}));

beforeEach(() => {
  vi.mocked(invoke).mockReset().mockResolvedValue(null);
  vi.mocked(sourcesClient.list).mockResolvedValue([]);
  vi.mocked(cliClient.check).mockRejectedValue(new Error("no"));
  vi.mocked(agentSkillsClient.list).mockRejectedValue(new Error("no"));
  // Set up ticketd reads the permission with the other settings states.
  vi.mocked(notificationClient.permission).mockResolvedValue({
    state: "not_asked",
    reported: true,
    settings: true,
  });
  vi.mocked(workspaceClient.openLink).mockResolvedValue(undefined);
  Object.assign(navigator, {
    clipboard: { writeText: vi.fn().mockResolvedValue(undefined) },
  });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.clearAllMocks();
});

/** The three agents the boards show: ready, one sign-in away, not installed. */
const BOARD = [
  {
    id: "claude-code",
    name: "Claude Code",
    status: "ready",
    version: "2.1.37",
    path: "/Users/sam/.local/bin/claude",
    sign_in_command: "claude /login",
  },
  {
    id: "codex",
    name: "Codex",
    status: "not_signed_in",
    version: "0.169.0",
    path: "/opt/homebrew/bin/codex",
    command: "codex login",
    sign_in_command: "codex login",
  },
  {
    id: "antigravity",
    name: "Antigravity",
    status: "not_installed",
    help_url: "https://antigravity.google/docs/ide/extensions/acp/",
    minimum_version: "1.5.2",
    sign_in_command: "agy",
  },
] as const;

function spied(harnesses: unknown[] = [...BOARD]) {
  const client = createMockChatClient({
    harnesses: harnesses as never,
  });
  client.harnesses = vi.fn(client.harnesses);
  client.harnessOptions = vi.fn(client.harnessOptions);
  return client;
}

/** Settings as the app mounts it: one state, the sidebar, and the page it selects. */
/** Shows the request the page sent to open Chats, which the app's Chats view reads. */
function ChatRequestProbe() {
  const { chatRequest } = useChatFeature();
  return (
    <output data-testid="chat-request">
      {chatRequest ? JSON.stringify(chatRequest.request) : ""}
    </output>
  );
}

function Settings({
  client,
  initial = "agents",
  onOpenAutomations = () => {},
}: {
  client: MockChatClient;
  initial?: SettingsPageId;
  onOpenAutomations?: () => void;
}) {
  const [selected, setSelected] = useState<SettingsPageId>(initial);
  return (
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <SettingsStateProvider onOpenPage={setSelected}>
            <SettingsNav
              selected={selected}
              onSelect={setSelected}
              onBack={() => {}}
            />
            <SettingsView
              selected={selected}
              onSelect={setSelected}
              onOpenAutomations={onOpenAutomations}
              onRestore={async () => {}}
            />
            <ChatRequestProbe />
          </SettingsStateProvider>
        </TestReads>
      </ChatProvider>
    </ChatClientContext>
  );
}

const settled = () => act(async () => {});
const row = (name: string) =>
  within(screen.getByRole("list", { name: "Chat apps" }))
    .getByText(name)
    .closest('[role="listitem"]') as HTMLElement;
const navItem = (name: string) =>
  within(screen.getByRole("complementary", { name: "Settings" })).getByRole(
    "button",
    { name: new RegExp(`^${name}`) },
  );
test("publishes a settled agent during a slow check and starts a forced read after a click", async () => {
  const client = spied();
  const settled = await client.harnesses();
  const claude = settled.find((agent) => agent.id === "claude-code");
  if (!claude) throw new Error("missing Claude fixture");

  let deliver:
    Parameters<NonNullable<MockChatClient["onHarnessSnapshot"]>>[0] | undefined;
  client.onHarnessSnapshot = (listener) => {
    deliver = listener;
    return () => {
      deliver = undefined;
    };
  };
  vi.mocked(client.harnesses).mockClear();
  let finishFirst!: (statuses: typeof settled) => void;
  let finishForced!: (statuses: typeof settled) => void;
  const first = new Promise<typeof settled>((resolve) => {
    finishFirst = resolve;
  });
  const forced = new Promise<typeof settled>((resolve) => {
    finishForced = resolve;
  });
  vi.mocked(client.harnesses)
    .mockReturnValueOnce(first)
    .mockReturnValueOnce(forced);

  render(<Settings client={client} />);
  await waitFor(() => expect(client.harnesses).toHaveBeenCalledTimes(1));
  act(() =>
    deliver?.({
      seq: 1,
      target_seq: 1,
      harness_id: claude.id,
      status: claude,
      usage: null,
      catalog: {
        options: null,
        error: null,
        stale: false,
        version: claude.version ?? null,
      },
      paused: false,
      removed: false,
    }),
  );
  expect(screen.getByRole("list", { name: "Chat apps" }).textContent).toContain(
    "Claude Code",
  );

  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(client.harnesses).toHaveBeenCalledWith(true);

  await act(async () => finishForced(settled));
  expect(screen.getByRole("list", { name: "Chat apps" }).textContent).toContain(
    "Codex",
  );
  await act(async () => finishFirst([claude]));
  expect(screen.getByRole("list", { name: "Chat apps" }).textContent).toContain(
    "Codex",
  );
});

test("Agents links to Agent skills", async () => {
  render(<Settings client={spied()} />);
  await screen.findByRole("list", { name: "Chat apps" });
  expect(
    screen.getByRole("heading", { level: 2, name: "On this computer" }),
  ).toBeTruthy();
  expect(screen.queryByRole("switch", { name: /^Chats/ })).toBeNull();
  expect(screen.queryByText("Experimental")).toBeNull();
  fireEvent.click(
    within(
      screen.getByText(/To use ticketd from an agent’s terminal/),
    ).getByRole("button", {
      name: "Agent skills",
    }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Agent skills" }),
  ).toBeTruthy();
});

test("Agent skills stays available when the first check fails", async () => {
  const client = spied();
  vi.mocked(client.harnesses).mockRejectedValue(new Error("Offline"));
  render(<Settings client={client} />);
  await screen.findByRole("alert");
  const footer = screen.getByText(/To use ticketd from an agent’s terminal/);
  fireEvent.click(within(footer).getByRole("button", { name: "Agent skills" }));
  await screen.findByRole("heading", { level: 1, name: "Agent skills" });
});

test("Agents checks sign-in and shows each agent’s readiness", async () => {
  const client = spied();
  render(<Settings client={client} />);
  await screen.findByRole("list", { name: "Chat apps" });
  await waitFor(() => expect(client.harnesses).toHaveBeenCalledTimes(1));
  await waitFor(() =>
    expect(row("Claude Code").textContent).toContain("Ready"),
  );

  expect(row("Claude Code").textContent).toContain(
    "Signed in · version 2.1.37",
  );
  expect(row("Codex").textContent).toContain("Not signed in");
  expect(row("Codex").textContent).toContain("Open Codex settings to sign in.");
  expect(row("Antigravity").textContent).toContain("Not installed");
  expect(row("Antigravity").textContent).toContain(
    "Install version 1.5.2 or newer to use it here.",
  );
  expect(
    within(row("Codex")).queryByRole("button", { name: /Copy command/ }),
  ).toBeNull();
  expect(
    within(row("Claude Code")).queryByRole("button", { name: /Copy command/ }),
  ).toBeNull();
  expect(screen.getByRole("button", { name: "Open Claude Code" })).toBeTruthy();
});

test("an agent with no known minimum version says only what to install", async () => {
  render(
    <Settings
      client={spied([
        { id: "claude-code", name: "Claude Code", status: "not_installed" },
      ])}
    />,
  );
  await screen.findByRole("list", { name: "Chat apps" });
  expect(
    await screen.findByText("Install Claude Code to use it here."),
  ).toBeTruthy();
});

test("Claude Code still offers its terminal sign-in command", async () => {
  render(
    <Settings
      client={spied([
        {
          id: "claude-code",
          name: "Claude Code",
          status: "not_signed_in",
          command: "claude /login",
        },
      ])}
    />,
  );
  await screen.findByRole("list", { name: "Chat apps" });
  fireEvent.click(
    within(row("Claude Code")).getByRole("button", {
      name: "Copy command for Claude Code",
    }),
  );
  await waitFor(() =>
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith("claude /login"),
  );
});

test("checks run again when the window regains focus, and Check again runs them too", async () => {
  const client = spied();
  render(<Settings client={client} />);
  await screen.findByRole("list", { name: "Chat apps" });
  await waitFor(() => expect(client.harnesses).toHaveBeenCalledTimes(1));
  await settled();

  // The person signs in to Codex in a terminal and comes back.
  client.setHarnesses([
    { ...BOARD[0] },
    { ...BOARD[1], status: "ready", command: null },
    { ...BOARD[2] },
  ] as never);
  fireEvent(window, new Event("focus"));
  await waitFor(() => expect(client.harnesses).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(row("Codex").textContent).toContain("Ready"));
  expect(
    within(row("Codex")).queryByRole("button", { name: /Copy command/ }),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  await waitFor(() => expect(client.harnesses).toHaveBeenCalledTimes(3));
});

test("Settings refocus rechecks a signed-out agent without forcing usage", async () => {
  const client = spied();
  client.onHarnessSnapshot = () => () => {};
  const statuses = await client.harnesses();
  const ready = statuses.map((agent) =>
    agent.id === "codex"
      ? { ...agent, status: "ready" as const, usable: true }
      : agent,
  );
  vi.mocked(client.harnesses)
    .mockClear()
    .mockImplementation(async (_force, readinessOnly) =>
      readinessOnly ? ready : statuses,
    );
  render(<Settings client={client} />);
  await waitFor(() =>
    expect(row("Codex").textContent).toContain("Not signed in"),
  );

  fireEvent.focus(window);
  await waitFor(() => expect(row("Codex").textContent).toContain("Ready"));
  expect(client.harnesses).toHaveBeenNthCalledWith(2, false, true);

  fireEvent.focus(window);
  await settled();
  expect(client.harnesses).toHaveBeenCalledTimes(2);
});

test.each([false, true])(
  "Settings queues one sign-in recheck when refocused during Force refresh (already ready: %s)",
  async (alreadyReady) => {
    const client = spied();
    client.onHarnessSnapshot = () => () => {};
    const signedOut = await client.harnesses();
    const signedIn = signedOut.map((agent) =>
      agent.id === "codex"
        ? { ...agent, status: "ready" as const, usable: true }
        : agent,
    );
    const pendingForce = deferred<typeof signedOut>();
    vi.mocked(client.harnesses)
      .mockClear()
      .mockImplementation(async (force, readinessOnly) =>
        force ? pendingForce.promise : readinessOnly ? signedIn : signedOut,
      );
    render(<Settings client={client} />);
    await waitFor(() =>
      expect(row("Codex").textContent).toContain("Not signed in"),
    );

    fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
    fireEvent.focus(window);
    fireEvent.focus(window);
    expect(client.harnesses).toHaveBeenCalledTimes(2);

    await act(async () =>
      pendingForce.resolve(alreadyReady ? signedIn : signedOut),
    );
    if (!alreadyReady)
      expect(client.harnesses).toHaveBeenNthCalledWith(3, false, true);
    expect(client.harnesses).toHaveBeenCalledTimes(alreadyReady ? 2 : 3);
    expect(row("Codex").textContent).toContain("Ready");
  },
);

test("an agent that could not be checked says so and offers Check again on its row", async () => {
  const client = spied([
    { id: "claude-code", name: "Claude Code", status: "unknown" },
  ]);
  render(<Settings client={client} />);
  await screen.findByRole("list", { name: "Chat apps" });
  await waitFor(() =>
    expect(row("Claude Code").textContent).toContain("Couldn't check"),
  );
  fireEvent.click(
    within(row("Claude Code")).getByRole("button", { name: "Check again" }),
  );
  await waitFor(() => expect(client.harnesses).toHaveBeenCalledTimes(2));
});

test("the nav's dot follows the same check: no usable agent needs setup", async () => {
  const client = spied([
    { id: "claude-code", name: "Claude Code", status: "not_installed" },
    { id: "codex", name: "Codex", status: "not_installed" },
  ]);
  render(<Settings client={client} />);
  await screen.findByRole("list", { name: "Chat apps" });
  await waitFor(() =>
    expect(
      within(navItem("Chat apps")).getByRole("img", { name: "Needs setup" }),
    ).toBeTruthy(),
  );
  // One check answered the page and the dot.
  expect(client.harnesses).toHaveBeenCalledTimes(1);
});

test("an Agents row opens its page with the same sidebar selection and a back control", async () => {
  rememberPick("claude-code", {
    model: "opus",
    effort: "high",
    permission: "default",
  });
  const client = spied();
  client.options.set("claude-code", opusOptions());
  render(<Settings client={client} />);
  await screen.findByRole("list", { name: "Chat apps" });
  await waitFor(() =>
    expect(row("Claude Code").textContent).toContain("Ready"),
  );
  const calls = vi.mocked(client.harnesses).mock.calls.length;

  fireEvent.click(row("Claude Code"));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Claude Code" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("navigation", { name: "Breadcrumb" }).textContent,
  ).toBe("AIChat appsClaude Code");
  expect(
    screen.getByRole("button", { name: "Back to Chat apps" }),
  ).toBeTruthy();
  expect(navItem("Claude Code").getAttribute("aria-current")).toBe("page");
  expect(
    screen.getByText("Runs your Chats with its own sign-in and settings."),
  ).toBeTruthy();

  // Sign-in: the agent's own word, and how to switch accounts its own way.
  const signIn = screen
    .getByRole("heading", { level: 2, name: "Sign-in" })
    .closest("section") as HTMLElement;
  expect(signIn.textContent).toContain("Signed in");
  expect(signIn.textContent).toContain(
    "Claude Code keeps its own sign-in. To switch accounts, run claude /login in a terminal.",
  );
  // Program: version and path; no path setting.
  const program = screen
    .getByRole("heading", { level: 2, name: "Program" })
    .closest("section") as HTMLElement;
  expect(program.textContent).toContain("2.1.37");
  expect(program.textContent).toContain("claude");
  expect(within(program).queryByRole("textbox")).toBeNull();
  expect(within(program).queryByRole("button")).toBeNull();
  // What New Chat last used, as a fact: not a picker.
  const start = screen
    .getByRole("heading", { level: 2, name: "New Chat starts with" })
    .closest("section") as HTMLElement;
  await within(start).findByText("Opus 5.5 · High · Ask before edits");
  expect(start.textContent).toContain(
    "What you last chose for Claude Code. Change it in New Chat.",
  );
  expect(within(start).queryByRole("combobox")).toBeNull();
  // Opening it did not check anything again.
  expect(client.harnesses).toHaveBeenCalledTimes(calls);

  fireEvent.click(screen.getByRole("button", { name: "Back to Chat apps" }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Chat apps" }),
  ).toBeTruthy();
});

test("Agent skills opens its own page and keeps it selected", async () => {
  render(<Settings client={spied()} />);
  await screen.findByRole("list", { name: "Chat apps" });
  fireEvent.click(navItem("Agent skills"));
  await screen.findByRole("heading", { level: 1, name: "Agent skills" });
  await settled();
  expect(
    screen.getByRole("heading", { level: 1, name: "Agent skills" }),
  ).toBeTruthy();
  expect(navItem("Agent skills").getAttribute("aria-current")).toBe("page");
  expect(navItem("Chat apps").getAttribute("aria-current")).toBeNull();
});

test("Escape and the breadcrumb return from an opened agent", async () => {
  render(<Settings client={spied()} initial="agent:codex" />);
  await screen.findByRole("heading", { level: 1, name: "Codex" });
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(
    await screen.findByRole("heading", { level: 1, name: "Chat apps" }),
  ).toBeTruthy();

  fireEvent.click(row("Codex"));
  await screen.findByRole("heading", { level: 1, name: "Codex" });
  fireEvent.click(
    within(screen.getByRole("navigation", { name: "Breadcrumb" })).getByRole(
      "button",
      { name: "Chat apps" },
    ),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Chat apps" }),
  ).toBeTruthy();
});

test("Codex Settings names the default account and describes its own model and effort", async () => {
  const client = spied();
  const account = { id: "work", name: "Studio `North`" };
  client.codexAccounts = async () => [account];
  client.codexDefaultAccount = async () => account.id;
  const systemOptions = await client.harnessOptions("codex");
  vi.mocked(client.harnessOptions).mockImplementation(async (_, id) =>
    id === account.id
      ? {
          ...systemOptions,
          models: systemOptions.models.map((model) => ({
            ...model,
            label: "GPT-6.2-Sol",
          })),
        }
      : systemOptions,
  );
  render(<Settings client={client} initial="agent:codex" />);
  await screen.findByText(
    `New Chats use ${account.name} · GPT-6.2-Sol · Medium effort`,
  );
  expect(screen.queryByText(/New Chats use System login/)).toBeNull();
});

test("Codex Settings offers browser sign-in for the system account", async () => {
  render(<Settings client={spied()} initial="agent:codex" />);
  await screen.findByRole("heading", { level: 1, name: "Codex" });
  expect(await screen.findByText("System login")).toBeTruthy();
  expect(screen.getAllByText("Not signed in").length).toBeGreaterThan(0);
  expect(screen.getByRole("button", { name: "Sign in" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Copy command/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "Open New Chat" })).toBeNull();
});

test("an agent that is not installed offers where to get it, in its opened view", async () => {
  render(<Settings client={spied()} initial="agent:antigravity" />);
  await screen.findByRole("heading", { level: 1, name: "Antigravity" });
  expect(screen.queryByRole("heading", { name: "Sign-in" })).toBeNull();
  const get = await screen.findByRole("button", { name: /Get Antigravity/ });
  expect(
    screen.getByText("Install version 1.5.2 or newer to use it here."),
  ).toBeTruthy();
  fireEvent.click(get);
  expect(workspaceClient.openLink).toHaveBeenCalledWith(
    "https://antigravity.google/docs/ide/extensions/acp/",
  );
});

test("Open New Chat leaves Settings for New Chat, starting with this agent", async () => {
  const client = spied();
  client.options.set("claude-code", opusOptions());
  render(<Settings client={client} initial="agent:claude-code" />);
  fireEvent.click(await screen.findByRole("button", { name: "Open New Chat" }));
  expect(localStorage.getItem("ticketd.chat-harness")).toBe("claude-code");
  // And it asks the app for New Chat, which is what leaves Settings.
  expect(
    JSON.parse(screen.getByTestId("chat-request").textContent ?? ""),
  ).toEqual({ kind: "new" });
});

test("the Agents page has no notifications row; they live on Attention", async () => {
  render(<Settings client={spied()} />);
  await screen.findByRole("list", { name: "Chat apps" });
  expect(screen.queryByText(/Notify me about Chats/)).toBeNull();
  expect(screen.queryByText("Harnesses")).toBeNull();
});

/** What Claude Code lists: Opus 5.5 at High, asking before edits. */
function opusOptions(): HarnessOptions {
  const base = HARNESS_OPTIONS.find(
    (item) => item.harness_id === "claude-code",
  );
  if (!base) throw new Error("fixture");
  return {
    ...base,
    models: [
      {
        id: "opus",
        label: "Opus 5.5",
        is_default: true,
        allowed: true,
        efforts: [
          { id: "high", label: "High", is_default: true, allowed: true },
        ],
      },
    ],
    permission: {
      current: null,
      changeable: true,
      applies_from: "next_turn",
      options: [
        {
          id: "default",
          label: "Ask before edits",
          is_default: true,
          allowed: true,
        },
      ],
    },
  };
}

test("Codex shows the system executable selected for new Chats", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd) =>
    cmd === "codex_installation"
      ? {
          recommended_version: "0.169.0",
          managed_executable: null,
          update: { status: "current" },
        }
      : null,
  );
  render(<Settings client={spied()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Codex" }));
  const installation = await screen.findByRole("region", {
    name: "Installation",
  });
  expect(
    await within(installation).findByText("System installation"),
  ).toBeTruthy();
  expect(within(installation).getByText("0.169.0")).toBeTruthy();
  expect(installation.textContent).toContain("/opt/homebrew/bin/codex");
  expect(
    within(installation).getByText("No compatible updates available."),
  ).toBeTruthy();
  expect(
    within(installation).queryByRole("button", { name: "Install Codex" }),
  ).toBeNull();
});

test.each([
  ["install", null],
  ["update", "/local/ticketd/agents/codex/releases/old/bin/codex"],
] as const)(
  "Settings offers to %s managed Codex for named accounts while System login stays compatible",
  async (operation, managed) => {
    let configured = false;
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === "codex_installation") {
        return {
          recommended_version: "0.169.0",
          managed_executable: configured ? "/local/new/bin/codex" : managed,
          named_fallback: !configured,
          update: { status: "available", version: "0.169.0" },
        };
      }
      if (cmd === `${operation}_codex`) {
        configured = true;
        return { status: "installed" };
      }
      return null;
    });
    const client = spied([{ ...BOARD[1], version: "0.168.0" }]);
    render(<Settings client={client} initial="agent:codex" />);
    const installation = within(
      await screen.findByRole("region", { name: "Installation" }),
    );
    expect(installation.getByText("Compatible")).toBeTruthy();
    expect(installation.getByText("0.168.0")).toBeTruthy();
    const button = await installation.findByRole("button", {
      name:
        operation === "install"
          ? "Install Codex for named accounts"
          : "Update Codex for named accounts",
    });
    expect(
      installation.queryByRole("button", {
        name: operation === "install" ? /Update Codex/ : /Install Codex/,
      }),
    ).toBeNull();
    fireEvent.click(button);
    await installation.findByText("Managed Codex is ready for named accounts.");
    expect(installation.getByText("0.168.0")).toBeTruthy();
    expect(installation.getByText("Compatible")).toBeTruthy();
  },
);

test("Settings never offers a managed Codex update without a managed executable", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd) =>
    cmd === "codex_installation"
      ? {
          recommended_version: null,
          managed_executable: null,
          named_fallback: true,
          update: { status: "available", version: "0.169.0" },
        }
      : null,
  );
  render(
    <Settings
      client={spied([{ ...BOARD[1], version: "0.168.0" }])}
      initial="agent:codex"
    />,
  );
  const installation = within(
    await screen.findByRole("region", { name: "Installation" }),
  );
  await installation.findByText(/Version 0\.169\.0 is available/);
  expect(installation.getByText("System installation")).toBeTruthy();
  expect(
    installation.queryByRole("button", { name: /Update Codex/ }),
  ).toBeNull();
  expect(
    installation.getByRole("button", { name: "Check again" }),
  ).toBeTruthy();
});

test("Codex keeps the path and identifies missing installation facts", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "codex_installation") throw new Error("Unavailable");
    return null;
  });
  const client = spied([{ ...BOARD[1], version: undefined }]);
  render(<Settings client={client} initial="agent:codex" />);
  const section = await screen.findByRole("region", { name: "Installation" });
  await within(section).findByText("Installation source unknown");
  expect(section.textContent).toContain("Version unknown");
  expect(section.textContent).toContain("/opt/homebrew/bin/codex");
});

test("Codex installation can be canceled, retried after a failure, and checked after success", async () => {
  const managed =
    "C:/Local/ticketd/agents/codex/releases/fixture/bin/codex.exe";
  const client = spied([
    BOARD[0],
    {
      ...BOARD[1],
      status: "not_installed",
      path: undefined,
      version: undefined,
    },
    BOARD[2],
  ]);
  const before = await client.harnesses();
  let installed = false;
  let finish: ((result: unknown) => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "codex_installation") {
      return {
        recommended_version: "0.169.0",
        managed_executable: installed ? managed : null,
        update: { status: installed ? "current" : "unavailable" },
      };
    }
    if (cmd === "install_codex") {
      const channel = (
        args as { progress: { onmessage: (value: unknown) => void } }
      ).progress;
      channel.onmessage("downloading");
      return new Promise((resolve) => {
        finish = resolve;
      });
    }
    if (cmd === "cancel_codex_installation") {
      finish?.({ status: "canceled" });
    }
    return null;
  });
  render(<Settings client={client} initial="agent:codex" />);
  const install = await screen.findByRole("button", { name: "Install Codex" });
  expect(screen.getByText("Codex isn’t installed")).toBeTruthy();
  expect(screen.getByText(/Recommended · Codex 0\.169\.0/)).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Accounts" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Open New Chat" })).toBeNull();
  install.focus();
  fireEvent.click(install);
  await screen.findByText("Downloading Codex…");
  const cancel = screen.getByRole("button", { name: "Cancel installation" });
  expect(document.activeElement).toBe(cancel);
  fireEvent.click(navItem("Appearance"));
  fireEvent.click(navItem("Chat apps"));
  fireEvent.click(await screen.findByRole("button", { name: /^Codex/ }));
  await screen.findByText("Downloading Codex…");
  const returnedCancel = screen.getByRole("button", {
    name: "Cancel installation",
  });
  returnedCancel.focus();
  fireEvent.click(returnedCancel);
  await screen.findByText("Installation canceled.");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Install Codex" }),
  );

  fireEvent.click(screen.getByRole("button", { name: "Install Codex" }));
  finish?.({ status: "failed", message: "Check your connection and retry." });
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Check your connection and retry.",
  );

  const retry = screen.getByRole("button", { name: "Retry installation" });
  expect(document.activeElement).toBe(retry);
  fireEvent.click(retry);
  installed = true;
  vi.mocked(client.harnesses).mockResolvedValue(
    before.map((agent) =>
      agent.id === "codex"
        ? {
            ...agent,
            status: "not_signed_in",
            path: managed,
            version: "codex-cli 0.169.0",
          }
        : agent,
    ),
  );
  finish?.({ status: "installed" });
  await screen.findByText("Managed by ticketd");
  expect(screen.getByText("codex-cli 0.169.0")).toBeTruthy();
});
test("Settings offers and retries an update for the selected managed Codex", async () => {
  const managed = "/local/ticketd/agents/codex/releases/old/bin/codex";
  const client = spied(
    BOARD.map((agent) =>
      agent.id === "codex"
        ? { ...agent, path: managed, version: "codex-cli 0.168.0" }
        : agent,
    ),
  );
  const before = await client.harnesses();
  let updated = false;
  const finishUpdate = deferred<{ status: "installed" }>();
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "codex_installation") {
      return {
        recommended_version: "0.169.0",
        managed_executable: updated ? "/local/new/bin/codex" : managed,
        update: updated
          ? { status: "current" }
          : { status: "available", version: "0.169.0" },
      };
    }
    if (cmd === "update_codex") {
      if (updated) {
        const channel = (
          args as { progress: { onmessage: (value: unknown) => void } }
        ).progress;
        channel.onmessage("downloading");
        return finishUpdate.promise;
      }
      return {
        status: "failed",
        message: "The package could not be verified.",
      };
    }
    return null;
  });
  render(<Settings client={client} initial="agent:codex" />);
  const installation = await screen.findByRole("region", {
    name: "Installation",
  });
  expect(within(installation).getByText("codex-cli 0.168.0")).toBeTruthy();
  const update = await within(installation).findByRole("button", {
    name: "Update Codex",
  });
  expect(within(installation).getByText(/0\.169\.0 is available/)).toBeTruthy();
  fireEvent.click(update);
  expect(
    (await within(installation).findByRole("alert")).textContent,
  ).toContain("The package could not be verified.");
  expect(within(installation).getByText("codex-cli 0.168.0")).toBeTruthy();
  updated = true;
  vi.mocked(client.harnesses).mockResolvedValue(
    before.map((agent) =>
      agent.id === "codex"
        ? {
            ...agent,
            path: "/local/new/bin/codex",
            version: "codex-cli 0.169.0",
          }
        : agent,
    ),
  );
  fireEvent.click(
    within(installation).getByRole("button", { name: "Retry update" }),
  );
  await within(installation).findByRole("button", { name: "Cancel update" });
  fireEvent.click(navItem("Appearance"));
  fireEvent.click(navItem("Chat apps"));
  fireEvent.click(await screen.findByRole("button", { name: /^Codex/ }));
  const restored = await screen.findByRole("region", { name: "Installation" });
  expect(within(restored).getByText(/Downloading Codex…/)).toBeTruthy();
  const cancel = within(restored).getByRole<HTMLButtonElement>("button", {
    name: "Cancel update",
  });
  expect(cancel.disabled).toBe(false);
  await act(async () => finishUpdate.resolve({ status: "installed" }));
  expect(
    await within(restored).findByText(
      "Codex updated. The next launch will use the new version.",
    ),
  ).toBeTruthy();
  expect(await within(restored).findByText("codex-cli 0.169.0")).toBeTruthy();
});

test("Settings can recheck an unavailable update check for an external Codex", async () => {
  let checked = false;
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd !== "codex_installation") return null;
    return {
      recommended_version: "0.169.0",
      managed_executable: "/local/ticketd/bin/codex",
      update: checked
        ? { status: "available", version: "0.169.0" }
        : { status: "unavailable" },
    };
  });
  const client = spied(
    BOARD.map((agent) =>
      agent.id === "codex" ? { ...agent, version: "0.168.0" } : agent,
    ),
  );
  render(<Settings client={client} initial="agent:codex" />);
  const installation = await screen.findByRole("region", {
    name: "Installation",
  });
  await within(installation).findByText("Update check unavailable.");
  checked = true;
  fireEvent.click(
    within(installation).getByRole("button", { name: "Check again" }),
  );
  expect(
    await within(installation).findByText(
      /Use your usual installer to update Codex/,
    ),
  ).toBeTruthy();
  expect(
    within(installation).queryByRole("button", { name: "Update Codex" }),
  ).toBeNull();
});

test("AgentPage waits 300 ms before showing Checking Codex, agent skeletons, or New Chat start skeleton", async () => {
  vi.useFakeTimers();
  try {
    const pendingHarnesses = deferred<never>();
    const pendingOptions = deferred<HarnessOptions>();
    const client = {
      ...spied(),
      harnesses: vi.fn().mockReturnValue(pendingHarnesses.promise),
      harnessOptions: vi.fn().mockReturnValue(pendingOptions.promise),
    };
    const view = render(<Settings client={client} initial="agent:codex" />);
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Checking Codex…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByText("Checking Codex…")).toBeTruthy();

    view.unmount();
    render(<Settings client={client} initial="agent:claude-code" />);
    act(() => void vi.advanceTimersByTime(299));
    expect(
      screen.queryByRole("status", { name: "Checking claude-code" }),
    ).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    const checking = screen.getByRole("status", {
      name: "Checking claude-code",
    });
    expect(
      [...checking.querySelectorAll('[data-slot="skeleton"]')].every((el) =>
        el.hasAttribute("data-immediate"),
      ),
    ).toBe(true);

    cleanup();
    const readyClient = {
      ...spied(),
      harnessOptions: vi.fn().mockReturnValue(pendingOptions.promise),
    };
    render(<Settings client={readyClient} initial="agent:claude-code" />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(document.querySelector('[data-slot="skeleton"]')).toBeNull();
    act(() => void vi.advanceTimersByTime(299));
    expect(document.querySelector('[data-slot="skeleton"]')).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    const startSkeleton = document.querySelector('[data-slot="skeleton"]');
    expect(startSkeleton?.hasAttribute("data-immediate")).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});

test("CodexInstallation Check again waits for checkAgain before refetching and avoids overlapping races", async () => {
  let infoCalls = 0;
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd !== "codex_installation") return null;
    infoCalls += 1;
    return {
      recommended_version: "0.169.0",
      managed_executable: "/local/ticketd/bin/codex",
      update: { status: "unavailable" },
    };
  });
  const firstRecheck = deferred<void>();
  const secondRecheck = deferred<void>();
  let calls = 0;
  const checkAgain = vi.fn(() => {
    calls += 1;
    return calls === 1 ? firstRecheck.promise : secondRecheck.promise;
  });
  const [agent] = await spied([
    { ...BOARD[1], version: "0.168.0" },
  ]).harnesses();
  if (!agent) throw new Error("Expected Codex fixture");
  render(
    <ChatClientContext.Provider value={spied()}>
      <CodexInstallation agent={agent} checkAgain={checkAgain} />
    </ChatClientContext.Provider>,
  );
  const installation = await screen.findByRole("region", {
    name: "Installation",
  });
  const checkAgainBtn = await within(installation).findByRole("button", {
    name: "Check again",
  });
  await waitFor(() => expect(infoCalls).toBe(1));

  fireEvent.click(checkAgainBtn);
  fireEvent.click(checkAgainBtn);
  expect(checkAgain).toHaveBeenCalledTimes(2);
  expect(infoCalls).toBe(1);

  await act(async () => firstRecheck.resolve());
  expect(infoCalls).toBe(1);

  await act(async () => secondRecheck.resolve());
  await waitFor(() => expect(infoCalls).toBe(2));
});

test("the nav hides individual Chat apps until Chat apps or one of its pages is open", async () => {
  const client = spied();
  render(<Settings client={client} initial="appearance" />);
  await settled();
  const nav = within(screen.getByRole("complementary", { name: "Settings" }));
  expect(nav.getByRole("button", { name: /^Chat apps/ })).toBeTruthy();
  expect(nav.queryByRole("button", { name: /^Claude Code/ })).toBeNull();
  expect(nav.queryByRole("button", { name: /^Codex/ })).toBeNull();
  expect(nav.queryByRole("button", { name: /^Antigravity/ })).toBeNull();

  // Opening Chat apps expands the harness entries under it.
  fireEvent.click(nav.getByRole("button", { name: /^Chat apps/ }));
  expect(await nav.findByRole("button", { name: /^Claude Code/ })).toBeTruthy();
  expect(nav.getByRole("button", { name: /^Codex/ })).toBeTruthy();
  expect(nav.getByRole("button", { name: /^Antigravity/ })).toBeTruthy();

  // Opening a specific Chat app keeps the sub-items expanded and selects it.
  fireEvent.click(nav.getByRole("button", { name: /^Codex/ }));
  await screen.findByRole("heading", { level: 1, name: "Codex" });
  expect(
    nav.getByRole("button", { name: /^Codex/ }).getAttribute("aria-current"),
  ).toBe("page");
  expect(nav.getByRole("button", { name: /^Claude Code/ })).toBeTruthy();

  // Navigating away collapses the harness sub-items again.
  fireEvent.click(nav.getByRole("button", { name: /^Appearance/ }));
  await screen.findByRole("heading", { level: 1, name: "Appearance" });
  expect(nav.queryByRole("button", { name: /^Claude Code/ })).toBeNull();
  expect(nav.queryByRole("button", { name: /^Codex/ })).toBeNull();
  expect(nav.queryByRole("button", { name: /^Antigravity/ })).toBeNull();
});
