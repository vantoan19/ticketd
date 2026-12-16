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
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { workspaceClient } from "@/lib/api/workspace";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import { SidebarSyncStatus } from "./SidebarSyncStatus";
import {
  agentUsageClient,
  type HarnessUsage,
  type HarnessUsageUpdate,
} from "./agent-usage";

vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { install: vi.fn() },
}));

const read = vi.spyOn(agentUsageClient, "read");
const cached = vi.spyOn(agentUsageClient, "cached");
const listenUsage = vi.spyOn(agentUsageClient, "listen");
let emitUsageUpdate: ((update: HarnessUsageUpdate) => void) | null = null;
const openSettings = vi.fn();
const refreshIndicators = vi.fn();
const readUsage = (percent: number): HarnessUsage => ({
  state: "reported",
  plan: "Plus",
  account: "sam@example.com",
  read_at: Math.floor(Date.now() / 1000),
  windows: [
    { label: "Session", used_percent: 12, resets_at: null },
    {
      label: "Weekly",
      used_percent: percent,
      resets_at: Math.floor(Date.now() / 1000) + 3600,
    },
  ],
});

beforeEach(() => {
  read.mockReset();
  cached.mockReset().mockResolvedValue([]);
  emitUsageUpdate = null;
  listenUsage.mockReset().mockImplementation(async (onUpdate) => {
    emitUsageUpdate = onUpdate;
    return () => {
      if (emitUsageUpdate === onUpdate) emitUsageUpdate = null;
    };
  });
  vi.spyOn(workspaceClient, "restorePoints").mockResolvedValue({
    points: [],
    total_bytes: 0,
  });
});
afterEach(() => {
  cleanup();
  vi.mocked(workspaceClient.restorePoints).mockRestore();
});

function mockAgents(
  usageAgent = "codex",
  claudeStatus: "ready" | "not_signed_in" = "ready",
) {
  const client = createMockChatClient({
    harnesses: [
      {
        id: "claude-code",
        name: "Claude Code",
        supports_usage: true,
        status:
          usageAgent === "claude-code" ? claudeStatus : "not_subscription",
      },
      {
        id: "codex",
        name: "Codex",
        supports_usage: true,
        status: usageAgent === "codex" ? "ready" : "not_subscription",
      },
      { id: "antigravity", name: "Antigravity", status: "sign_in_unknown" },
    ],
  });
  const harnesses = client.harnesses;
  client.harnesses = vi.fn(async (force) => {
    const statuses = await harnesses(force);
    if (force) {
      await Promise.all(
        statuses
          .filter((agent) => agent.status === "ready" && agent.supports_usage)
          .map(async (agent) => {
            const usage = await agentUsageClient
              .read(agent.id, { force: true })
              .catch((): HarnessUsage => ({
                state: "unavailable",
                account: null,
                plan: null,
                read_at: null,
                windows: [],
              }));
            emitUsageUpdate?.({ harness_id: agent.id, usage });
          }),
      );
    }
    return statuses;
  });
  return client;
}

async function openPopup(
  skill: "installed" | "update_available" = "installed",
  client = mockAgents(),
  skillAgent = "codex",
) {
  render(
    <ChatClientContext value={client}>
      <SettingsNavigation value={openSettings}>
        <SettingsStateContext.Provider
          value={{
            query: "",
            setQuery: () => {},
            openPage: openSettings,
            needsSetup: {},
            refreshIndicators,
            agentSkills: [
              {
                id: skillAgent,
                name: skillAgent === "claude-code" ? "Claude Code" : "Codex",
                path: "",
                detected: true,
                state: skill,
                error: null,
              },
            ],
          }}
        >
          <SidebarSyncStatus />
        </SettingsStateContext.Provider>
      </SettingsNavigation>
    </ChatClientContext>,
    { wrapper: RestorePointsProvider },
  );
  fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
  return screen.findByRole("button", { name: "Codex" });
}

test.each([79, 80, 100])(
  "shows the tightest window with %i percent consumed",
  async (percent) => {
    read.mockResolvedValue(readUsage(percent));
    const row = await openPopup();
    if (percent === 100) {
      expect(await screen.findByText("Limit reached")).toBeTruthy();
    } else {
      expect(await screen.findByText(`${percent}% used`)).toBeTruthy();
      expect(!!row.querySelector("[data-tone=attention]")).toBe(percent >= 80);
    }
    fireEvent.click(row, { detail: 1 });
    const card = within(
      await screen.findByRole("region", { name: "Codex details" }),
    );
    expect(card.getByText("Plus")).toBeTruthy();
    expect(card.getByText("sam@example.com")).toBeTruthy();
    expect(
      card
        .getByRole("progressbar", { name: "Session" })
        .getAttribute("aria-valuenow"),
    ).toBe("12");
    expect(
      card
        .getByRole("progressbar", { name: "Weekly" })
        .getAttribute("aria-valuenow"),
    ).toBe(String(percent));
  },
);

test("ignores an expired limit and keeps windows without a reported reset", async () => {
  const usage = readUsage(79);
  usage.windows.unshift({
    label: "Expired window",
    used_percent: 100,
    resets_at: Math.floor(Date.now() / 1000) - 120,
  });
  read.mockResolvedValue(usage);
  const row = await openPopup();
  expect(await screen.findByText("79% used")).toBeTruthy();
  expect(screen.queryByText("Limit reached")).toBeNull();
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Codex details" }),
  );
  expect(card.getByRole("progressbar", { name: "Session" })).toBeTruthy();
  expect(
    card.queryByRole("progressbar", { name: "Expired window" }),
  ).toBeNull();
});

test("keeps the skill fix while usage is unavailable and skips refresh for Antigravity", async () => {
  read.mockRejectedValue(new Error("timeout"));
  vi.mocked(agentSkillsClient.install).mockResolvedValue({ backup: null });
  const row = await openPopup("update_available");
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Codex details" }),
  );
  expect(card.getByText("Older than this app")).toBeTruthy();
  await act(async () =>
    fireEvent.click(card.getByRole("button", { name: "Update skill" })),
  );
  expect(agentSkillsClient.install).toHaveBeenCalledWith("codex", false);
  const other = screen.getByRole("button", { name: "Antigravity" });
  fireEvent.click(other, { detail: 1 });
  expect(screen.getAllByText("Not reported").length).toBeGreaterThan(0);
  expect(
    screen.queryByRole("button", {
      name: "Refresh Antigravity usage",
      hidden: true,
    }),
  ).toBeNull();
});

test("drops an in-flight reading when readiness changes on focus and checks the new account", async () => {
  const client = mockAgents();
  let settleFirst!: (value: HarnessUsage) => void;
  read.mockReturnValueOnce(
    new Promise((resolve) => {
      settleFirst = resolve;
    }),
  );
  const row = await openPopup("installed", client);
  expect(await screen.findByText("Reading usage…")).toBeTruthy();
  await waitFor(() => expect(read).toHaveBeenCalledTimes(1));

  client.setHarnesses([
    {
      id: "codex",
      name: "Codex",
      supports_usage: true,
      status: "not_signed_in",
    },
  ]);
  fireEvent.focus(window);
  expect(await screen.findByText("Signed out")).toBeTruthy();
  await act(async () => settleFirst(readUsage(100)));
  expect(read).toHaveBeenCalledTimes(1);
  expect(screen.queryByText("Limit reached")).toBeNull();
  fireEvent.click(row, { detail: 1 });
  expect(screen.queryByText("sam@example.com")).toBeNull();
});

test("rejects a queued usage update from the previous sign-in for the same executable", async () => {
  const client = mockAgents();
  let generation = 0;
  const harnesses = client.harnesses;
  client.harnesses = async () =>
    (await harnesses()).map((agent) => ({
      ...agent,
      usage_generation: generation,
    }));
  read
    .mockResolvedValueOnce(readUsage(79))
    .mockReturnValue(new Promise(() => {}));
  await openPopup("installed", client);
  expect(await screen.findByText("79% used")).toBeTruthy();

  generation = 1;
  fireEvent.focus(window);
  await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
  expect(screen.queryByText("79% used")).toBeNull();

  act(() =>
    emitUsageUpdate?.({
      harness_id: "codex",
      generation: 0,
      usage: readUsage(95),
    }),
  );
  expect(screen.queryByText("95% used")).toBeNull();
  act(() =>
    emitUsageUpdate?.({
      harness_id: "codex",
      generation: 1,
      usage: readUsage(23),
    }),
  );
  expect(await screen.findByText("23% used")).toBeTruthy();
});

test("shows every window without inferring an account-wide outage from a label", async () => {
  const now = Math.floor(Date.now() / 1000);
  let resolveUsage!: (usage: HarnessUsage) => void;
  read.mockReturnValue(
    new Promise((resolve) => {
      resolveUsage = resolve;
    }),
  );
  await openPopup("installed", mockAgents("claude-code"), "claude-code");
  const row = screen.getByRole("button", { name: "Claude Code" });
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Claude Code details" }),
  );
  expect(card.getByText("Reading usage…")).toBeTruthy();
  await waitFor(() =>
    expect(read).toHaveBeenCalledExactlyOnceWith("claude-code"),
  );
  await act(async () =>
    resolveUsage({
      state: "reported",
      plan: "Max",
      account: "sample@example.com",
      read_at: now,
      windows: [
        { label: "Session", used_percent: 100, resets_at: now + 60 },
        { label: "Weekly", used_percent: 86, resets_at: now + 6 * 24 * 3600 },
        { label: "Fable weekly", used_percent: 40, resets_at: null },
      ],
    }),
  );
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  expect(card.getByText("Max")).toBeTruthy();
  expect(card.getByText("sample@example.com")).toBeTruthy();
  expect(card.queryByText(/chats wait until/i)).toBeNull();
  expect(card.queryByText("ticketd skill")).toBeNull();
  expect(
    within(card.getByText("Session")).getByText(
      /^resets (at |\w{3} )\d{2}:\d{2}$/,
    ),
  ).toBeTruthy();
  expect(
    card
      .getByRole("progressbar", { name: "Fable weekly" })
      .getAttribute("aria-valuenow"),
  ).toBe("40");
});

test("rechecks Claude Code after native sign-in and shows an unreported plan", async () => {
  const client = mockAgents("claude-code", "not_signed_in");
  read.mockResolvedValue({
    state: "not_reported",
    read_at: null,
    plan: "Team",
    account: null,
    windows: [],
  });
  await openPopup("installed", client);
  const row = screen.getByRole("button", { name: "Claude Code" });
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Claude Code details" }),
  );
  expect(card.getByRole("button", { name: "Sign in" })).toBeTruthy();
  expect(read).not.toHaveBeenCalled();

  client.setHarnesses([
    {
      id: "claude-code",
      name: "Claude Code",
      supports_usage: true,
      status: "ready",
    },
  ]);
  fireEvent.focus(window);
  expect(await card.findByText("Team")).toBeTruthy();
  expect(card.getByText("Not reported")).toBeTruthy();
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(read).toHaveBeenCalledExactlyOnceWith("claude-code");
});

test("keeps an exhausted limit while refreshing and clears it when the account cannot be confirmed", async () => {
  read.mockResolvedValueOnce(readUsage(100));
  let fail!: (reason: Error) => void;
  read.mockReturnValueOnce(
    new Promise((_, reject) => {
      fail = reject;
    }),
  );
  const row = await openPopup();
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(card.getByText(/reading usage/i)).toBeTruthy();
  expect(card.getByText(/usage read just now/i)).toBeTruthy();
  expect(card.getByText("Plus")).toBeTruthy();
  expect(card.getByText("sam@example.com")).toBeTruthy();
  expect(
    card
      .getByRole("progressbar", { name: "Weekly" })
      .getAttribute("aria-valuenow"),
  ).toBe("100");
  expect(
    screen.getByRole("heading", { name: "1 thing needs you" }),
  ).toBeTruthy();

  await act(async () => fail(new Error("timeout")));
  expect(card.getByText("Couldn’t check usage")).toBeTruthy();
  expect(card.queryByText("Plus")).toBeNull();
  expect(card.queryByText("sam@example.com")).toBeNull();
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(
    screen.queryByRole("heading", { name: "1 thing needs you" }),
  ).toBeNull();
});

test("a failed refresh can retain the most recent limit for a confirmed account", async () => {
  read.mockResolvedValueOnce({ ...readUsage(100), identity: "workspace-a" });
  read.mockResolvedValueOnce({
    state: "unavailable",
    identity: "workspace-a",
    account: null,
    plan: null,
    read_at: null,
    windows: [],
  });
  const row = await openPopup();
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await card.findByText(/couldn’t refresh usage/i)).toBeTruthy();
  expect(card.getByText("sam@example.com")).toBeTruthy();
  expect(card.getByRole("progressbar", { name: "Weekly" })).toBeTruthy();
});

test("reopening the popup and refocusing reuse cached usage, while Refresh forces a fresh read", async () => {
  read.mockResolvedValueOnce({ ...readUsage(72), identity: "workspace-a" });
  read.mockResolvedValueOnce({ ...readUsage(85), identity: "workspace-a" });
  const row = await openPopup();
  expect(await screen.findByText("72% used")).toBeTruthy();
  expect(read).toHaveBeenCalledExactlyOnceWith("codex");

  // Refocusing does not wipe cached usage or re-read when binding is unchanged.
  fireEvent.focus(window);
  expect(screen.getByText("72% used")).toBeTruthy();
  expect(screen.queryByText("Reading usage…")).toBeNull();
  expect(read).toHaveBeenCalledTimes(1);

  // Closing and reopening shows cached usage immediately without another read.
  const trigger = screen.getByRole("button", { name: /Sync status/ });
  fireEvent.click(trigger);
  fireEvent.click(trigger);
  expect(await screen.findByText("72% used")).toBeTruthy();
  expect(read).toHaveBeenCalledTimes(1);

  // Clicking Refresh forces a fresh probe with `{ force: true }`.
  fireEvent.click(row, { detail: 1 });
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await screen.findByText("85% used")).toBeTruthy();
  expect(read).toHaveBeenNthCalledWith(2, "codex", { force: true });
});

test("pushed host usage updates the sidebar attention state before opening and updates open cards without flashing", async () => {
  const client = mockAgents();
  render(
    <ChatClientContext value={client}>
      <SettingsNavigation value={openSettings}>
        <SettingsStateContext.Provider
          value={{
            query: "",
            setQuery: () => {},
            openPage: openSettings,
            needsSetup: {},
            refreshIndicators,
            agentSkills: [],
          }}
        >
          <SidebarSyncStatus />
        </SettingsStateContext.Provider>
      </SettingsNavigation>
    </ChatClientContext>,
    { wrapper: RestorePointsProvider },
  );
  await waitFor(() => expect(emitUsageUpdate).not.toBeNull());

  // Background push while popup is closed flags attention on the sidebar trigger.
  await act(async () => {
    emitUsageUpdate?.({
      harness_id: "codex",
      usage: { ...readUsage(84), identity: "workspace-a" },
    });
  });
  expect(
    screen.getByRole("button", { name: /Sync status: 1 thing needs you/ }),
  ).toBeTruthy();

  // Opening the popup renders the pushed value immediately without calling read.
  fireEvent.click(
    screen.getByRole("button", { name: /Sync status: 1 thing needs you/ }),
  );
  expect(await screen.findByText("84% used")).toBeTruthy();
  expect(read).not.toHaveBeenCalled();

  // Another pushed update refreshes the open popup smoothly in place.
  await act(async () => {
    emitUsageUpdate?.({
      harness_id: "codex",
      usage: { ...readUsage(55), identity: "workspace-a" },
    });
  });
  expect(await screen.findByText("55% used")).toBeTruthy();
  expect(screen.queryByText("Reading usage…")).toBeNull();
});

test("keeps the reading state active if a background push settles before a manual force refresh completes", async () => {
  read.mockResolvedValueOnce({ ...readUsage(60), identity: "workspace-a" });
  let resolveForced!: (usage: HarnessUsage) => void;
  read.mockReturnValueOnce(
    new Promise((resolve) => {
      resolveForced = resolve;
    }),
  );
  const row = await openPopup();
  expect(await screen.findByText("60% used")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));

  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(card.getByText(/reading usage/i)).toBeTruthy();

  // An in-flight automatic probe settles first and pushes an update, while force refresh is still pending.
  await act(async () => {
    emitUsageUpdate?.({
      harness_id: "codex",
      usage: { ...readUsage(65), identity: "workspace-a" },
    });
  });
  expect(card.getByText(/reading usage/i)).toBeTruthy();
  expect(screen.getByText("65% used")).toBeTruthy();

  // Once the forced read completes, the spinner clears with the post-click observation.
  await act(async () =>
    resolveForced({ ...readUsage(70), identity: "workspace-a" }),
  );
  expect(await screen.findByText("70% used")).toBeTruthy();
  expect(card.queryByText(/reading usage/i)).toBeNull();
});

test("hydrates already-cached backend usage even when cached() resolves before harness checks finish", async () => {
  cached.mockResolvedValueOnce([
    {
      harness_id: "codex",
      usage: { ...readUsage(88), identity: "workspace-a" },
    },
  ]);
  await openPopup();
  expect(await screen.findByText("88% used")).toBeTruthy();
  expect(read).not.toHaveBeenCalled();
});

test("rehydrates a retained reading on reconnect and prefers a live push during hydration", async () => {
  const client = mockAgents();
  const update = (percent: number) => ({
    harness_id: "codex",
    usage: { ...readUsage(percent), identity: "workspace-a" },
  });
  cached.mockResolvedValueOnce([update(20)]);
  await openPopup("installed", client);
  await screen.findByText("20% used");
  cleanup();

  cached.mockResolvedValueOnce([update(50)]);
  await openPopup("installed", client);
  await screen.findByText("50% used");
  cleanup();

  let finish!: (updates: HarnessUsageUpdate[]) => void;
  cached.mockReturnValueOnce(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  await openPopup("installed", client);
  act(() => emitUsageUpdate?.(update(90)));
  await screen.findByText("90% used");
  await act(async () => finish([update(60)]));
  expect(screen.queryByText("60% used")).toBeNull();
  expect(screen.getByText("90% used")).toBeTruthy();
});

test("keeps a live usage push when an older cached() snapshot resolves afterward before configuration", async () => {
  const client = mockAgents();
  let resolveHarnesses!: (
    harnesses: Awaited<ReturnType<typeof client.harnesses>>,
  ) => void;
  vi.spyOn(client, "harnesses").mockReturnValueOnce(
    new Promise((resolve) => {
      resolveHarnesses = resolve;
    }),
  );
  let resolveCached!: (updates: HarnessUsageUpdate[]) => void;
  cached.mockReturnValueOnce(
    new Promise((resolve) => {
      resolveCached = resolve;
    }),
  );
  render(
    <ChatClientContext value={client}>
      <SettingsNavigation value={openSettings}>
        <SettingsStateContext.Provider
          value={{
            query: "",
            setQuery: () => {},
            openPage: openSettings,
            needsSetup: {},
            refreshIndicators,
            agentSkills: [],
          }}
        >
          <SidebarSyncStatus />
        </SettingsStateContext.Provider>
      </SettingsNavigation>
    </ChatClientContext>,
    { wrapper: RestorePointsProvider },
  );
  await waitFor(() => expect(emitUsageUpdate).not.toBeNull());

  // Live update arrives before harnesses() or cached() settle.
  await act(async () => {
    emitUsageUpdate?.({
      harness_id: "codex",
      usage: { ...readUsage(91), identity: "workspace-a" },
    });
  });
  // Older cached() snapshot resolves afterward and must not clobber the live push.
  await act(async () => {
    resolveCached([
      {
        harness_id: "codex",
        usage: { ...readUsage(42), identity: "workspace-a" },
      },
    ]);
  });
  await act(async () => {
    resolveHarnesses([
      {
        id: "codex",
        name: "Codex",
        supports_usage: true,
        status: "ready",
        usable: true,
        word: { word: "Ready", dot: false },
        problem: null,
        message: null,
        command: null,
        sign_in_command: "codex login",
        minimum_version: null,
        help_url: null,
        path: "/usr/local/bin/codex",
        version: "1.0.0",
        mark_id: "codex",
        sync_status_mark_id: null,
      },
    ]);
  });

  fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
  expect(await screen.findByText("91% used")).toBeTruthy();
  expect(read).not.toHaveBeenCalled();
});

test("a different known identity clears its predecessor's usage even if the reread fails", async () => {
  read.mockResolvedValueOnce({ ...readUsage(100), identity: "workspace-a" });
  read.mockResolvedValueOnce({
    ...readUsage(0),
    state: "unavailable",
    identity: "workspace-b",
    read_at: null,
    windows: [],
  });
  const row = await openPopup();
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await card.findByText("Couldn’t check usage")).toBeTruthy();
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(screen.queryByText("Limit reached")).toBeNull();
});

test("drops an exhausted Claude Code observation when the reported plan changes", async () => {
  read.mockResolvedValueOnce({ ...readUsage(100), account: null, plan: "Max" });
  read.mockResolvedValueOnce({
    state: "not_reported",
    plan: "Team",
    account: null,
    read_at: null,
    windows: [],
  });
  await openPopup("installed", mockAgents("claude-code"));
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Claude Code" }), {
    detail: 1,
  });
  const card = within(
    screen.getByRole("region", { name: "Claude Code details" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await card.findByText("Team")).toBeTruthy();
  expect(card.getByText("Not reported")).toBeTruthy();
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(screen.queryByText("Limit reached")).toBeNull();
});

test("an exhausted Claude model window keeps the skill fix without a chat-wide wait", async () => {
  const now = Math.floor(Date.now() / 1000);
  read.mockResolvedValue({
    ...readUsage(100),
    windows: [
      { label: "Fable weekly", used_percent: 100, resets_at: now + 60 },
    ],
  });
  await openPopup("update_available", mockAgents("claude-code"), "claude-code");
  const row = screen.getByRole("button", { name: "Claude Code" });
  fireEvent.click(row, { detail: 1 });
  const card = within(
    screen.getByRole("region", { name: "Claude Code details" }),
  );
  expect(await card.findByText(/Limit reached · usage read/)).toBeTruthy();
  expect(card.queryByText(/chats wait until/)).toBeNull();
  expect(card.getByText("Older than this app")).toBeTruthy();
  expect(card.getByRole("button", { name: "Update skill" })).toBeTruthy();
});
