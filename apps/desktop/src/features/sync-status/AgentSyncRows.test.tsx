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
import {
  ChatClientContext,
  type HarnessSnapshot,
  type HarnessStatus,
  type HarnessUsage,
} from "@/features/chats/client";
import {
  createMockChatClient,
  harnessStatus,
} from "@/features/chats/mock-client";
import { harnessStore } from "@/features/chats/harness-store";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { agentSkillsClient } from "@/lib/api/agent-skills";
import { workspaceClient } from "@/lib/api/workspace";
import { SettingsStateContext } from "@/features/settings/use-settings-state";
import { SidebarSyncStatus } from "./SidebarSyncStatus";

vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { install: vi.fn() },
}));

const openSettings = vi.fn();
const refreshIndicators = vi.fn();
const emptyCatalog = {
  options: null,
  error: null,
  stale: false,
  version: null,
};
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

type HarnessController = {
  client: ReturnType<typeof createMockChatClient>;
  read: ReturnType<typeof vi.fn<(harnessId: string, force?: boolean) => Promise<HarnessUsage>>>;
  cached: ReturnType<typeof vi.fn<() => Promise<HarnessSnapshot[]>>>;
  emitSnapshot: (snapshot: HarnessSnapshot) => void;
  snap: (
    harnessId: string,
    usage: HarnessUsage | null,
    overrides?: Partial<HarnessSnapshot> & {
      statusOverride?: HarnessStatus | null;
      generation?: number;
      previous?: HarnessUsage;
    },
  ) => HarnessSnapshot;
  isListening: () => boolean;
};

let activeController: HarnessController | null = null;

beforeEach(() => {
  activeController = null;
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
): HarnessController {
  const seed = [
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
  ] as const;
  const client = createMockChatClient({
    harnesses: [...seed],
  });
  let seq = 0;
  const targetSeqs = new Map<string, number>();
  let currentStatuses: HarnessStatus[] = seed.map(harnessStatus);
  let listener: ((snapshot: HarnessSnapshot) => void) | undefined;
  const read = vi.fn<
    (harnessId: string, force?: boolean) => Promise<HarnessUsage>
  >(async () => ({
    state: "unavailable",
    account: null,
    plan: null,
    read_at: null,
    windows: [],
  }));
  const cached = vi.fn<() => Promise<HarnessSnapshot[]>>(async () => []);

  const snap: HarnessController["snap"] = (
    harnessId,
    usage,
    overrides = {},
  ) => {
    const { statusOverride, generation = 0, previous, ...rest } = overrides;
    const status =
      statusOverride !== undefined
        ? statusOverride
        : (currentStatuses.find((item) => item.id === harnessId) ?? null);
    const nextSeq = rest.seq ?? ++seq;
    const nextTargetSeq =
      rest.target_seq ?? (targetSeqs.get(harnessId) ?? 0) + 1;
    targetSeqs.set(harnessId, Math.max(targetSeqs.get(harnessId) ?? 0, nextTargetSeq));
    return {
      seq: nextSeq,
      target_seq: nextTargetSeq,
      harness_id: harnessId,
      status,
      usage: usage
        ? {
            generation,
            usage,
            ...(previous && { previous }),
          }
        : null,
      catalog: emptyCatalog,
      paused: false,
      removed: false,
      ...rest,
    };
  };

  const baseHarnesses = client.harnesses;
  client.harnesses = vi.fn(async (force) => {
    const statuses = await baseHarnesses(force);
    currentStatuses = statuses;
    if (force) {
      await Promise.all(
        statuses
          .filter((agent) => agent.status === "ready" && agent.supports_usage)
          .map(async (agent) => {
            const usage = await read(agent.id, true).catch(
              (): HarnessUsage => ({
                state: "unavailable",
                account: null,
                plan: null,
                read_at: null,
                windows: [],
              }),
            );
            listener?.(
              snap(agent.id, usage, {
                statusOverride: agent,
                generation: agent.usage_generation ?? 0,
              }),
            );
          }),
      );
    }
    return statuses;
  });
  client.harnessSnapshots = () => cached();
  client.onHarnessSnapshot = (cb) => {
    listener = cb;
    return () => {
      if (listener === cb) listener = undefined;
    };
  };
  client.refreshHarnessTarget = async (harnessId, options) => {
    const statuses = await baseHarnesses();
    currentStatuses = statuses;
    const agent = statuses.find((item) => item.id === harnessId) ?? null;
    const usage =
      agent?.status === "ready" && agent.supports_usage && options?.withUsage
        ? await read(harnessId, options.force).catch(
            (): HarnessUsage => ({
              state: "unavailable",
              account: null,
              plan: null,
              read_at: null,
              windows: [],
            }),
          )
        : null;
    const next = snap(harnessId, usage, {
      statusOverride: agent,
      generation: agent?.usage_generation ?? 0,
    });
    listener?.(next);
    return next;
  };
  const controller: HarnessController = {
    client,
    read,
    cached,
    emitSnapshot: (snapshot) => listener?.(snapshot),
    snap,
    isListening: () => Boolean(listener),
  };
  activeController = controller;
  return controller;
}

async function openPopup(
  skill: "installed" | "update_available" = "installed",
  controller = mockAgents(),
  skillAgent = "codex",
) {
  render(
    <ChatClientContext value={controller.client}>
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
    const ctrl = mockAgents();
    ctrl.cached.mockImplementation(async () => [
      ctrl.snap("codex", readUsage(percent)),
    ]);
    const row = await openPopup("installed", ctrl);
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
  const ctrl = mockAgents();
  const usage = readUsage(79);
  usage.windows.unshift({
    label: "Expired window",
    used_percent: 100,
    resets_at: Math.floor(Date.now() / 1000) - 120,
  });
  ctrl.cached.mockImplementation(async () => [ctrl.snap("codex", usage)]);
  const row = await openPopup("installed", ctrl);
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
  const ctrl = mockAgents();
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("codex", {
      state: "unavailable",
      account: null,
      plan: null,
      read_at: null,
      windows: [],
    }),
  ]);
  vi.mocked(agentSkillsClient.install).mockResolvedValue({ backup: null });
  const row = await openPopup("update_available", ctrl);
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

test("drops usage when a newer snapshot reports sign-out", async () => {
  const ctrl = mockAgents();
  const row = await openPopup("installed", ctrl);
  const statuses = await ctrl.client.harnesses();
  const codex = statuses.find((item) => item.id === "codex");
  if (!codex) throw new Error("missing codex");
  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", readUsage(100), { statusOverride: codex }),
    );
  });
  expect(await screen.findByText("Limit reached")).toBeTruthy();

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", null, {
        statusOverride: { ...codex, status: "not_signed_in", usable: false },
      }),
    );
  });
  expect(await screen.findByText("Signed out")).toBeTruthy();
  expect(screen.queryByText("Limit reached")).toBeNull();
  fireEvent.click(row, { detail: 1 });
  expect(screen.queryByText("sam@example.com")).toBeNull();
});

test("rejects a stale snapshot with lower target_seq from a previous sign-in", async () => {
  const ctrl = mockAgents();
  const statuses = await ctrl.client.harnesses();
  const codex = statuses.find((item) => item.id === "codex");
  if (!codex) throw new Error("missing codex");
  await openPopup("installed", ctrl);

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", readUsage(79), {
        seq: 1,
        target_seq: 1,
        statusOverride: { ...codex, usage_generation: 0 },
        generation: 0,
      }),
    );
  });
  expect(await screen.findByText("79% used")).toBeTruthy();

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", null, {
        seq: 5,
        target_seq: 2,
        statusOverride: { ...codex, usage_generation: 1 },
        generation: 1,
      }),
    );
  });
  expect(screen.queryByText("79% used")).toBeNull();

  // Older target_seq snapshot must be dropped.
  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", readUsage(95), {
        seq: 6,
        target_seq: 1,
        statusOverride: { ...codex, usage_generation: 0 },
        generation: 0,
      }),
    );
  });
  expect(screen.queryByText("95% used")).toBeNull();

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", readUsage(23), {
        seq: 7,
        target_seq: 3,
        statusOverride: { ...codex, usage_generation: 1 },
        generation: 1,
      }),
    );
  });
  expect(await screen.findByText("23% used")).toBeTruthy();
});

test("shows every window without inferring an account-wide outage from a label", async () => {
  const now = Math.floor(Date.now() / 1000);
  const ctrl = mockAgents("claude-code");
  await openPopup("installed", ctrl, "claude-code");
  const statuses = await ctrl.client.harnesses();
  const claude = statuses.find((item) => item.id === "claude-code");
  if (!claude) throw new Error("missing claude");
  const row = screen.getByRole("button", { name: "Claude Code" });
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Claude Code details" }),
  );
  expect(card.getByText("Reading usage…")).toBeTruthy();
  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap(
        "claude-code",
        {
          state: "reported",
          plan: "Max",
          account: "sample@example.com",
          read_at: now,
          windows: [
            { label: "Session", used_percent: 100, resets_at: now + 60 },
            {
              label: "Weekly",
              used_percent: 86,
              resets_at: now + 6 * 24 * 3600,
            },
            { label: "Fable weekly", used_percent: 40, resets_at: null },
          ],
        },
        { statusOverride: claude },
      ),
    );
  });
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
  const ctrl = mockAgents("claude-code", "not_signed_in");
  await openPopup("installed", ctrl);
  const statuses = await ctrl.client.harnesses();
  const claude = statuses.find((item) => item.id === "claude-code");
  if (!claude) throw new Error("missing claude");
  const row = screen.getByRole("button", { name: "Claude Code" });
  fireEvent.click(row, { detail: 1 });
  const card = within(
    await screen.findByRole("region", { name: "Claude Code details" }),
  );
  expect(card.getByRole("button", { name: "Sign in" })).toBeTruthy();

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap(
        "claude-code",
        {
          state: "not_reported",
          read_at: null,
          plan: "Team",
          account: null,
          windows: [],
        },
        { statusOverride: { ...claude, status: "ready", usable: true } },
      ),
    );
  });
  expect(await card.findByText("Team")).toBeTruthy();
  expect(card.getByText("Not reported")).toBeTruthy();
  expect(card.queryByRole("progressbar")).toBeNull();
});

test("keeps an exhausted limit while refreshing and clears it when the account cannot be confirmed", async () => {
  const ctrl = mockAgents();
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("codex", readUsage(100)),
  ]);
  let fail!: (reason: Error) => void;
  ctrl.read.mockReturnValueOnce(
    new Promise((_, reject) => {
      fail = reject;
    }),
  );
  const row = await openPopup("installed", ctrl);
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
  const ctrl = mockAgents();
  const initial = { ...readUsage(100), identity: "workspace-a" };
  ctrl.cached.mockImplementation(async () => [ctrl.snap("codex", initial)]);
  ctrl.read.mockResolvedValueOnce({
    state: "unavailable",
    identity: "workspace-a",
    account: null,
    plan: null,
    read_at: null,
    windows: [],
  });
  const row = await openPopup("installed", ctrl);
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await card.findByText(/couldn’t refresh usage/i)).toBeTruthy();
  expect(card.getByText("sam@example.com")).toBeTruthy();
  expect(card.getByRole("progressbar", { name: "Weekly" })).toBeTruthy();
});

test("reopening the popup and refocusing reuse cached usage, while Refresh forces a fresh read", async () => {
  const ctrl = mockAgents();
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("codex", { ...readUsage(72), identity: "workspace-a" }),
  ]);
  ctrl.read.mockResolvedValueOnce({
    ...readUsage(85),
    identity: "workspace-a",
  });
  const row = await openPopup("installed", ctrl);
  expect(await screen.findByText("72% used")).toBeTruthy();
  expect(ctrl.read).not.toHaveBeenCalled();

  fireEvent.focus(window);
  expect(screen.getByText("72% used")).toBeTruthy();
  expect(screen.queryByText("Reading usage…")).toBeNull();
  expect(ctrl.read).not.toHaveBeenCalled();

  const trigger = screen.getByRole("button", { name: /Sync status/ });
  fireEvent.click(trigger);
  fireEvent.click(trigger);
  expect(await screen.findByText("72% used")).toBeTruthy();
  expect(ctrl.read).not.toHaveBeenCalled();

  fireEvent.click(row, { detail: 1 });
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await screen.findByText("85% used")).toBeTruthy();
  expect(ctrl.read).toHaveBeenCalledExactlyOnceWith("codex", true);
});

test("pushed host usage updates the sidebar attention state before opening and updates open cards without flashing", async () => {
  const ctrl = mockAgents();
  const statuses = await ctrl.client.harnesses();
  const codex = statuses.find((item) => item.id === "codex");
  if (!codex) throw new Error("missing codex");
  render(
    <ChatClientContext value={ctrl.client}>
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
  await waitFor(() => expect(activeController?.isListening()).toBe(true));

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap(
        "codex",
        { ...readUsage(84), identity: "workspace-a" },
        { statusOverride: codex },
      ),
    );
  });
  expect(
    screen.getByRole("button", { name: /Sync status: 1 thing needs you/ }),
  ).toBeTruthy();

  fireEvent.click(
    screen.getByRole("button", { name: /Sync status: 1 thing needs you/ }),
  );
  expect(await screen.findByText("84% used")).toBeTruthy();
  expect(ctrl.read).not.toHaveBeenCalled();

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap(
        "codex",
        { ...readUsage(55), identity: "workspace-a" },
        { statusOverride: codex },
      ),
    );
  });
  expect(await screen.findByText("55% used")).toBeTruthy();
  expect(screen.queryByText("Reading usage…")).toBeNull();
});

test("hydrates already-cached backend usage even when cached() resolves before harness checks finish", async () => {
  const ctrl = mockAgents();
  let resolveHarnesses!: (statuses: HarnessStatus[]) => void;
  const baseHarnesses = ctrl.client.harnesses;
  ctrl.client.harnesses = vi.fn(
    () =>
      new Promise<HarnessStatus[]>((resolve) => {
        resolveHarnesses = resolve;
      }),
  );
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("codex", { ...readUsage(88), identity: "workspace-a" }),
  ]);
  render(
    <ChatClientContext value={ctrl.client}>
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
  fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
  expect(await screen.findByText("88% used")).toBeTruthy();
  await act(async () => resolveHarnesses(await baseHarnesses()));
  expect(screen.getByText("88% used")).toBeTruthy();
  expect(ctrl.read).not.toHaveBeenCalled();
});

test("keeps a live usage push when an older cached snapshot resolves afterward", async () => {
  const ctrl = mockAgents();
  const statuses = await ctrl.client.harnesses();
  const codex = statuses.find((item) => item.id === "codex");
  if (!codex) throw new Error("missing codex");
  let resolveHarnesses!: (next: HarnessStatus[]) => void;
  ctrl.client.harnesses = vi.fn(
    () =>
      new Promise<HarnessStatus[]>((resolve) => {
        resolveHarnesses = resolve;
      }),
  );
  let resolveCached!: (snapshots: HarnessSnapshot[]) => void;
  ctrl.cached.mockReturnValueOnce(
    new Promise((resolve) => {
      resolveCached = resolve;
    }),
  );
  render(
    <ChatClientContext value={ctrl.client}>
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
  await waitFor(() => expect(ctrl.isListening()).toBe(true));

  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap(
        "codex",
        { ...readUsage(91), identity: "workspace-a" },
        { seq: 5, target_seq: 2, statusOverride: codex },
      ),
    );
  });
  await act(async () => {
    resolveCached([
      ctrl.snap(
        "codex",
        { ...readUsage(42), identity: "workspace-a" },
        { seq: 2, target_seq: 1, statusOverride: codex },
      ),
    ]);
    resolveHarnesses(statuses);
  });

  fireEvent.click(screen.getByRole("button", { name: /Sync status/ }));
  expect(await screen.findByText("91% used")).toBeTruthy();
  expect(ctrl.read).not.toHaveBeenCalled();
});

test("a different known identity clears its predecessor's usage even if the reread fails", async () => {
  const ctrl = mockAgents();
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("codex", { ...readUsage(100), identity: "workspace-a" }),
  ]);
  ctrl.read.mockResolvedValueOnce({
    ...readUsage(0),
    state: "unavailable",
    identity: "workspace-b",
    read_at: null,
    windows: [],
  });
  const row = await openPopup("installed", ctrl);
  expect(await screen.findByText("Limit reached")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await card.findByText("Couldn’t check usage")).toBeTruthy();
  expect(card.queryByRole("progressbar")).toBeNull();
  expect(screen.queryByText("Limit reached")).toBeNull();
});

test("drops an exhausted Claude Code observation when the reported plan changes", async () => {
  const ctrl = mockAgents("claude-code");
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("claude-code", {
      ...readUsage(100),
      account: null,
      plan: "Max",
    }),
  ]);
  ctrl.read.mockResolvedValueOnce({
    state: "not_reported",
    plan: "Team",
    account: null,
    read_at: null,
    windows: [],
  });
  await openPopup("installed", ctrl, "claude-code");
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
  const ctrl = mockAgents("claude-code");
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("claude-code", {
      ...readUsage(100),
      windows: [
        { label: "Fable weekly", used_percent: 100, resets_at: now + 60 },
      ],
    }),
  ]);
  await openPopup("update_available", ctrl, "claude-code");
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

test("keeps the reading state active if a background push settles before a manual force refresh completes", async () => {
  const ctrl = mockAgents();
  ctrl.cached.mockImplementation(async () => [
    ctrl.snap("codex", { ...readUsage(60), identity: "workspace-a" }),
  ]);
  let resolveForced!: (usage: HarnessUsage) => void;
  ctrl.read.mockReturnValueOnce(
    new Promise((resolve) => {
      resolveForced = resolve;
    }),
  );
  const row = await openPopup("installed", ctrl);
  expect(await screen.findByText("60% used")).toBeTruthy();
  fireEvent.click(row, { detail: 1 });
  const card = within(screen.getByRole("region", { name: "Codex details" }));

  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  expect(await card.findByText(/reading usage/i)).toBeTruthy();

  // An in-flight background snapshot settles first while the manual Force refresh is still pending.
  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", { ...readUsage(65), identity: "workspace-a" }),
    );
  });
  expect(card.getByText(/reading usage/i)).toBeTruthy();
  expect(screen.getByText("65% used")).toBeTruthy();

  await act(async () => {
    resolveForced({ ...readUsage(70), identity: "workspace-a" });
  });
  expect(await screen.findByText("70% used")).toBeTruthy();
  expect(card.queryByText(/reading usage/i)).toBeNull();
});

test("rehydrates a retained reading on reconnect and prefers a live push during hydration", async () => {
  const ctrl = mockAgents();
  const update = (percent: number, seq: number, target_seq: number) =>
    ctrl.snap(
      "codex",
      { ...readUsage(percent), identity: "workspace-a" },
      { seq, target_seq },
    );
  ctrl.cached.mockImplementationOnce(async () => [update(20, 1, 1)]);
  await openPopup("installed", ctrl);
  await screen.findByText("20% used");
  cleanup();

  ctrl.cached.mockImplementationOnce(async () => [update(50, 2, 2)]);
  await openPopup("installed", ctrl);
  await screen.findByText("50% used");
  cleanup();

  let finish!: (snapshots: HarnessSnapshot[]) => void;
  ctrl.cached.mockReturnValueOnce(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  await openPopup("installed", ctrl);
  await act(async () => {
    ctrl.emitSnapshot(update(90, 5, 4));
  });
  await screen.findByText("90% used");
  await act(async () => finish([update(60, 3, 3)]));
  expect(screen.queryByText("60% used")).toBeNull();
  expect(screen.getByText("90% used")).toBeTruthy();
});

test("drops an in-flight refresh reading that settles after a newer sign-out snapshot", async () => {
  const ctrl = mockAgents();
  const statuses = await ctrl.client.harnesses();
  const codex = statuses.find((item) => item.id === "codex");
  if (!codex) throw new Error("missing codex");
  let resolveSlow!: (snapshot: HarnessSnapshot) => void;
  ctrl.client.refreshHarnessTarget = vi.fn(
    () =>
      new Promise<HarnessSnapshot>((resolve) => {
        resolveSlow = resolve;
      }),
  );
  const row = await openPopup("installed", ctrl);
  const pending = harnessStore(ctrl.client).refreshTarget("codex", undefined, {
    force: true,
    withUsage: true,
  });
  await waitFor(() => expect(resolveSlow).toBeDefined());

  // Newer sign-out snapshot arrives while the earlier read is still in flight.
  await act(async () => {
    ctrl.emitSnapshot(
      ctrl.snap("codex", null, {
        seq: 10,
        target_seq: 5,
        statusOverride: { ...codex, status: "not_signed_in", usable: false },
      }),
    );
  });
  expect(await screen.findByText("Signed out")).toBeTruthy();

  await act(async () => {
    resolveSlow(
      ctrl.snap("codex", readUsage(100), {
        seq: 3,
        target_seq: 2,
        statusOverride: codex,
      }),
    );
    await pending;
  });
  expect(screen.queryByText("Limit reached")).toBeNull();
  fireEvent.click(row, { detail: 1 });
  expect(screen.queryByText("sam@example.com")).toBeNull();
});
