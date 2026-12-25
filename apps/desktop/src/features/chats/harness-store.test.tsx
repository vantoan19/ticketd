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
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type ChatClient,
  type HarnessOptions,
  type HarnessSnapshot,
  type HarnessStatus,
  type HarnessUsage,
} from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  harnessStore,
  useAgentChecks,
  useHarnessOptions,
  useHarnessUsage,
} from "@/features/chats/harness-store";
import { UsageDialog } from "@/features/sync-status/UsageDialog";
import { deferred } from "@/lib/workspace-reads/test-support";

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const WORK_ID = "8a816453-4463-48ae-83da-3d2c52234f4a";
const PERSONAL_ID = "1b108625-037a-4124-9c68-20d3eb109bd0";

const emptyCatalog = {
  options: null,
  error: null,
  stale: false,
  version: null,
};

function makeUsage(used_percent: number, identity = "acct-a"): HarnessUsage {
  return {
    state: "reported",
    identity,
    account: null,
    plan: "Plus",
    read_at: Math.floor(Date.now() / 1000),
    windows: [
      { label: "Weekly", scope: "account", used_percent, resets_at: null },
    ],
  };
}

function makeSnapshot(
  harness_id: string,
  seq: number,
  target_seq: number,
  overrides: Partial<HarnessSnapshot> = {},
): HarnessSnapshot {
  return {
    seq,
    target_seq,
    harness_id,
    status: null,
    usage: null,
    catalog: emptyCatalog,
    paused: false,
    removed: false,
    ...overrides,
  };
}

test("applies monotonic per-target snapshots and preserves live pushes ahead of initial hydration", async () => {
  const client = createMockChatClient({
    harnesses: [
      {
        id: "codex",
        name: "Codex",
        status: "ready",
        supports_usage: true,
        path: "/bin/codex",
        version: "0.177.4",
      },
    ],
  });
  const [codex] = await client.harnesses();
  if (!codex) throw new Error("missing codex");
  const initialHydration = deferred<HarnessSnapshot[]>();
  let pushSnapshot: ((snapshot: HarnessSnapshot) => void) | undefined;
  client.harnessSnapshots = () => initialHydration.promise;
  client.onHarnessSnapshot = (listener) => {
    pushSnapshot = listener;
    return () => {
      pushSnapshot = undefined;
    };
  };

  function Probe() {
    const { checks } = useAgentChecks({ readOnShow: false });
    const usage = useHarnessUsage(checks.harnesses, false);
    const agent = checks.harnesses[0];
    const window = agent
      ? usage.reading(agent)?.observation?.windows[0]
      : undefined;
    return (
      <div data-testid="probe">
        {checks.phase}:{agent?.status ?? "none"}:{window?.used_percent ?? "none"}
      </div>
    );
  }

  render(
    <ChatClientContext value={client}>
      <Probe />
    </ChatClientContext>,
  );

  // Live push arrives before initial harnessSnapshots() resolves.
  act(() => {
    pushSnapshot?.(
      makeSnapshot("codex", 10, 2, {
        status: codex,
        usage: { generation: 1, usage: makeUsage(40) },
      }),
    );
  });
  await waitFor(() =>
    expect(screen.getByTestId("probe").textContent).toBe("done:ready:40"),
  );

  // Stale initial hydration (lower target_seq) must be dropped.
  await act(async () => {
    initialHydration.resolve([
      makeSnapshot("codex", 9, 1, {
        status: { ...codex, status: "not_signed_in", usable: false },
        usage: { generation: 1, usage: makeUsage(95) },
      }),
    ]);
  });
  expect(screen.getByTestId("probe").textContent).toBe("done:ready:40");

  // Same target_seq with lower or equal seq must be dropped.
  act(() => {
    pushSnapshot?.(
      makeSnapshot("codex", 10, 2, {
        status: codex,
        usage: { generation: 1, usage: makeUsage(88) },
      }),
    );
    pushSnapshot?.(
      makeSnapshot("codex", 5, 2, {
        status: codex,
        usage: { generation: 1, usage: makeUsage(77) },
      }),
    );
  });
  expect(screen.getByTestId("probe").textContent).toBe("done:ready:40");

  // Higher target_seq replaces the snapshot cleanly.
  act(() => {
    pushSnapshot?.(
      makeSnapshot("codex", 11, 3, {
        status: codex,
        usage: { generation: 1, usage: makeUsage(62) },
      }),
    );
  });
  expect(screen.getByTestId("probe").textContent).toBe("done:ready:62");
});

test("mid-batch invalidation settles phase to done without overwriting the invalidated target", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "codex", name: "Codex", status: "ready" },
      { id: "claude-code", name: "Claude Code", status: "ready" },
    ],
  });
  const seeded = await client.harnesses();
  const batch = deferred<HarnessStatus[]>();
  let pushSnapshot: ((snapshot: HarnessSnapshot) => void) | undefined;
  client.onHarnessSnapshot = (listener) => {
    pushSnapshot = listener;
    return () => {};
  };
  client.harnesses = vi.fn(() => batch.promise);

  function Probe() {
    const { checks } = useAgentChecks();
    return (
      <div data-testid="state">
        {checks.phase}:{checks.harnesses.map((h) => h.id).join(",")}
      </div>
    );
  }

  render(
    <ChatClientContext value={client}>
      <Probe />
    </ChatClientContext>,
  );
  await waitFor(() =>
    expect(screen.getByTestId("state").textContent).toBe("loading:"),
  );

  // Invalidate Codex while harnesses() batch is still in flight.
  act(() => {
    pushSnapshot?.(makeSnapshot("codex", 5, 2, { status: null }));
  });
  await act(async () => {
    batch.resolve(seeded);
  });

  // Phase settles to "done" (never stuck "loading") and stale Codex entry is ignored.
  expect(screen.getByTestId("state").textContent).toBe("done:claude-code");
});

test("persists options across unmounts, confirms stale cold-paint catalogs, invalidates on binary change, and retries on force refresh", async () => {
  const client = createMockChatClient({
    harnesses: [
      {
        id: "codex",
        name: "Codex",
        status: "ready",
        path: "/bin/codex",
        version: "0.177.4",
      },
    ],
  });
  const [codex] = await client.harnesses();
  if (!codex) throw new Error("missing codex");
  const liveOptions = await client.harnessOptions("codex");
  const optionsSpy = vi.spyOn(client, "harnessOptions");
  let pushSnapshot: ((snapshot: HarnessSnapshot) => void) | undefined;
  client.onHarnessSnapshot = (listener) => {
    pushSnapshot = listener;
    return () => {};
  };
  client.harnessSnapshots = async () => [
    makeSnapshot("codex", 1, 1, {
      status: codex,
      catalog: {
        options: {
          harness_id: "codex",
          models: [
            {
              id: "stale-model",
              label: "Stale Model",
              is_default: true,
              allowed: true,
              efforts: [],
            },
          ],
        },
        error: null,
        stale: true,
        version: "0.177.4",
      },
    }),
  ];

  const liveDeferred = deferred<HarnessOptions>();
  optionsSpy.mockReturnValueOnce(liveDeferred.promise);

  function OptionsProbe() {
    const catalog = useHarnessOptions("codex");
    return (
      <div data-testid="opts">
        {catalog?.phase ?? "none"}:
        {catalog?.options?.models.map((m) => m.id).join(",") ?? "empty"}:
        {catalog?.stale ? "stale" : "fresh"}
      </div>
    );
  }

  const view = render(
    <ChatClientContext value={client}>
      <OptionsProbe />
    </ChatClientContext>,
  );

  // Cold-paint stale snapshot renders immediately while one live confirmation starts.
  await waitFor(() =>
    expect(screen.getByTestId("opts").textContent).toBe(
      "loading:stale-model:stale",
    ),
  );
  expect(optionsSpy).toHaveBeenCalledTimes(1);

  await act(async () => liveDeferred.resolve(liveOptions));
  expect(screen.getByTestId("opts").textContent).toContain("fresh");
  expect(screen.getByTestId("opts").textContent).toContain("gpt-5.5-codex");

  // Unmounting and remounting reuses cached options with zero extra IPC calls.
  view.unmount();
  render(
    <ChatClientContext value={client}>
      <OptionsProbe />
    </ChatClientContext>,
  );
  expect(screen.getByTestId("opts").textContent).toContain("gpt-5.5-codex");
  expect(optionsSpy).toHaveBeenCalledTimes(1);

  // Changing binary version invalidates options and triggers a fresh load.
  optionsSpy.mockImplementationOnce(async () => ({
    harness_id: "codex",
    models: [
      {
        id: "v2-model",
        label: "V2 Model",
        is_default: true,
        allowed: true,
        efforts: [],
      },
    ],
  }));
  act(() => {
    pushSnapshot?.(
      makeSnapshot("codex", 2, 2, {
        status: { ...codex, version: "0.178.0" },
      }),
    );
  });
  await waitFor(() =>
    expect(screen.getByTestId("opts").textContent).toBe(
      "done:v2-model:fresh",
    ),
  );
  expect(optionsSpy).toHaveBeenCalledTimes(2);

  // Force refresh retries a failed options load even when path/version are unchanged.
  const store = harnessStore(client);
  optionsSpy.mockRejectedValueOnce(new Error("Temporary outage"));
  await act(async () => {
    await store.ensureOptions("codex", undefined, { force: true });
  });
  expect(store.getTarget("codex")?.catalog.error).toBeTruthy();

  optionsSpy.mockImplementationOnce(async () => ({
    harness_id: "codex",
    models: [
      {
        id: "recovered-model",
        label: "Recovered",
        is_default: true,
        allowed: true,
        efforts: [],
      },
    ],
  }));
  await act(async () => {
    await store.ensureOptions("codex", undefined, { force: true });
  });
  expect(optionsSpy).toHaveBeenLastCalledWith("codex", undefined, true);
  expect(screen.getByTestId("opts").textContent).toBe(
    "done:recovered-model:fresh",
  );
});

test("UsageDialog force-refreshes only the viewed Harness, named account, or Codex rows", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "codex", name: "Codex", status: "ready", supports_usage: true },
      {
        id: "claude-code",
        name: "Claude Code",
        status: "ready",
        supports_usage: true,
      },
      { id: "antigravity", name: "Antigravity", status: "ready" },
    ],
  });
  const list = await client.harnesses();
  const codex = list.find((h) => h.id === "codex");
  const claude = list.find((h) => h.id === "claude-code");
  if (!codex || !claude) throw new Error("missing fixture harnesses");

  const harnessesSpy = vi.spyOn(client, "harnesses");
  const refreshTarget = vi.spyOn(client, "refreshHarnessTarget");
  client.onHarnessSnapshot = () => () => {};

  // 1) Viewing Claude Code refreshes only claude-code.
  const claudeView = render(
    <ChatClientContext value={client}>
      <UsageDialog
        system={claude}
        usage={{ now: Date.now(), reading: () => undefined }}
        view="system"
        onView={() => {}}
      />
    </ChatClientContext>,
  );
  harnessesSpy.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  await waitFor(() => expect(refreshTarget).toHaveBeenCalledTimes(1));
  expect(refreshTarget).toHaveBeenCalledWith("claude-code", {
    force: true,
    withUsage: true,
  });
  expect(harnessesSpy).not.toHaveBeenCalled();
  claudeView.unmount();

  // 2) Viewing a named Codex account refreshes only that account.
  refreshTarget.mockClear();
  const work = { id: WORK_ID, name: "Work" };
  const personal = { id: PERSONAL_ID, name: "Personal" };
  const namedView = render(
    <ChatClientContext value={client}>
      <UsageDialog
        system={codex}
        accounts={[work, personal]}
        usage={{ now: Date.now(), reading: () => undefined }}
        view={WORK_ID}
        onView={() => {}}
      />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  await waitFor(() => expect(refreshTarget).toHaveBeenCalledTimes(1));
  expect(refreshTarget).toHaveBeenCalledWith("codex", {
    accountId: WORK_ID,
    force: true,
    withUsage: true,
  });
  expect(harnessesSpy).not.toHaveBeenCalled();
  namedView.unmount();

  // 3) Viewing "all" refreshes only Codex System login + Codex accounts (never Claude or Antigravity).
  refreshTarget.mockClear();
  const allView = render(
    <ChatClientContext value={client}>
      <UsageDialog
        system={codex}
        accounts={[work, personal]}
        usage={{ now: Date.now(), reading: () => undefined }}
        view="all"
        onView={() => {}}
      />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  await waitFor(() => expect(refreshTarget).toHaveBeenCalledTimes(3));
  const calledTargets = refreshTarget.mock.calls.map(
    ([harnessId, opts]) => `${harnessId}:${opts?.accountId ?? "system"}`,
  );
  expect(calledTargets.sort()).toEqual([
    `codex:${PERSONAL_ID}`,
    `codex:${WORK_ID}`,
    "codex:system",
  ]);
  expect(harnessesSpy).not.toHaveBeenCalled();
  allView.unmount();
});

test("UsageDialog surfaces refresh failure and clears it on retry with updated announcement", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "codex", name: "Codex", status: "ready", supports_usage: true },
    ],
  });
  const [codex] = await client.harnesses();
  if (!codex) throw new Error("missing codex");
  client.onHarnessSnapshot = () => () => {};
  const refreshTarget = vi
    .spyOn(client, "refreshHarnessTarget")
    .mockRejectedValueOnce(new Error("Offline"))
    .mockResolvedValueOnce(
      makeSnapshot("codex", 2, 2, {
        status: codex,
        usage: { generation: 1, usage: makeUsage(35) },
      }),
    );

  render(
    <ChatClientContext value={client}>
      <UsageDialog
        system={codex}
        usage={{ now: Date.now(), reading: () => undefined }}
        view="system"
        onView={() => {}}
      />
    </ChatClientContext>,
  );
  const dialog = screen.getByRole("dialog", { name: "System login usage" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Force refresh" }));
  expect(await within(dialog).findByRole("alert")).toBeTruthy();

  fireEvent.click(within(dialog).getByRole("button", { name: "Force refresh" }));
  await waitFor(() => expect(within(dialog).queryByRole("alert")).toBeNull());
  expect(refreshTarget).toHaveBeenCalledTimes(2);
  expect(within(dialog).getByRole("status").textContent).toContain(
    "Usage refresh complete. System login, 65% left.",
  );
});

test("minimal fake client without refreshHarnessTarget falls back cleanly via harnesses()", async () => {
  const client: ChatClient = {
    ...createMockChatClient({
      harnesses: [{ id: "codex", name: "Codex", status: "ready" }],
    }),
  };
  delete client.refreshHarnessTarget;
  const harnessesSpy = vi.spyOn(client, "harnesses");
  const store = harnessStore(client);
  await store.refreshTarget("codex", undefined, { force: true, withUsage: true });
  expect(harnessesSpy).toHaveBeenCalledWith(true);
});
