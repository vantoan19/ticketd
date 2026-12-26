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
import { afterEach, expect, it, vi } from "vitest";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatClientContext,
  type ChatClient,
  type HarnessSnapshot,
  type HarnessUsage,
} from "@/features/chats/client";
import { deferred } from "@/lib/workspace-reads/test-support";
import { UsageDialog } from "@/features/sync-status/UsageDialog";
import { useTrackedCodexAccounts } from "@/features/chats/harness-store";
import { CodexSystemLogin } from "./CodexSystemLogin";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it("rechecks the system login after browser sign-in completes", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  if (!codex) throw new Error("Expected a Codex fixture");
  const signIn = vi
    .spyOn(client, "signInToCodex")
    .mockImplementation(async (_attempt, onProgress) => {
      onProgress("browser_opened");
      return "signed_in";
    });
  let finishCheck: () => void = () => {};
  const checkAgain = vi.fn(
    () =>
      new Promise<void>((resolve) => {
        finishCheck = resolve;
      }),
  );
  const view = (ready: boolean | undefined) => (
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin
        agent={
          ready === undefined
            ? undefined
            : {
                ...codex,
                status: ready ? "ready" : "not_signed_in",
                usable: ready,
              }
        }
        checkAgain={checkAgain}
      />
    </ChatClientContext.Provider>
  );
  const rendered = render(view(false));
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
  await vi.waitFor(() => expect(checkAgain).toHaveBeenCalledOnce());
  rendered.rerender(view(undefined));
  expect(screen.getByText("Checking Codex sign-in…")).toBeTruthy();
  expect(signIn).toHaveBeenCalledTimes(1);
  rendered.rerender(view(true));
  await act(async () => finishCheck());
  expect(screen.getByText("Signed in")).toBeTruthy();
});

it("cancels the active browser sign-in and lets the user retry after a failure", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  if (!codex) throw new Error("Expected a Codex fixture");
  let resolveCancel: (() => void) | undefined;
  const first = new Promise<"canceled">((resolve) => {
    resolveCancel = () => resolve("canceled");
  });
  const signIn = vi
    .spyOn(client, "signInToCodex")
    .mockImplementationOnce((_attempt, onProgress) => {
      onProgress("browser_opened");
      return first;
    })
    .mockResolvedValueOnce("failed");
  const cancel = vi
    .spyOn(client, "cancelCodexSignIn")
    .mockImplementation(async () => {
      resolveCancel?.();
    });
  render(
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin
        agent={{ ...codex, status: "not_signed_in", usable: false }}
        checkAgain={vi.fn()}
      />
    </ChatClientContext.Provider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
  expect(screen.getByText("Finish signing in in your browser.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(cancel).toHaveBeenCalledWith(signIn.mock.calls[0]?.[0]);
  expect(await screen.findByText("Sign-in canceled.")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(
    await screen.findByText("Codex couldn’t finish signing in."),
  ).toBeTruthy();
  expect(signIn.mock.calls[1]?.[0]).not.toBe(signIn.mock.calls[0]?.[0]);
  expect(
    screen.getByRole("button", { name: "Retry" }).closest("button")?.disabled,
  ).toBe(false);
});

it("publishes a named account after sign-in and returns focus when an addition is canceled", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  if (!codex) throw new Error("Expected a Codex fixture");
  const account = { id: "617333f5-5f20-4e42-8cc3-075060ffeb96", name: "Work" };
  const list = vi.spyOn(client, "codexAccounts").mockResolvedValue([]);
  const pending = vi.fn<() => Promise<string[]>>().mockResolvedValue([]);
  client.pendingCodexCleanup = pending;
  const signIn = vi
    .spyOn(client, "signInToCodex")
    .mockImplementationOnce(async () => {
      pending.mockResolvedValue(["c8ad40cd-1eed-4c2a-bb72-dd6b596f984a"]);
      return "canceled";
    })
    .mockImplementationOnce(async () => {
      list.mockResolvedValue([account]);
      return "signed_in";
    });
  render(
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin agent={codex} checkAgain={vi.fn()} />
    </ChatClientContext.Provider>,
  );
  const add = screen.getByRole("button", { name: "Add account" });
  fireEvent.click(add);
  fireEvent.change(screen.getByLabelText("Account name"), {
    target: { value: "Personal" },
  });
  fireEvent.click(screen.getByRole("button", { name: /^Sign in$/ }));
  await screen.findByText("Sign-in canceled.");
  await screen.findByRole("button", { name: "Retry cleanup" });
  expect(document.activeElement).toBe(add);
  expect(screen.queryByText("Personal")).toBeNull();

  fireEvent.click(add);
  fireEvent.change(screen.getByLabelText("Account name"), {
    target: { value: " Work " },
  });
  fireEvent.click(screen.getByRole("button", { name: /^Sign in$/ }));
  await screen.findByText("Work");
  expect(signIn.mock.calls.map((call) => call[2])).toEqual([
    "Personal",
    "Work",
  ]);
});

it("keeps the Add account form busy and ignores an older catalog during post-sign-in refresh", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  type Accounts = Awaited<ReturnType<typeof client.codexAccounts>>;
  const initial = deferred<Accounts>();
  const added = deferred<Accounts>();
  const list = vi
    .spyOn(client, "codexAccounts")
    .mockReturnValueOnce(initial.promise)
    .mockReturnValue(added.promise);
  vi.spyOn(client, "signInToCodex").mockResolvedValue("signed_in");
  render(
    <ChatClientContext value={client}>
      <CodexSystemLogin agent={codex} checkAgain={vi.fn()} />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Add account" }));
  fireEvent.change(screen.getByLabelText("Account name"), {
    target: { value: "Work" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
  await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Cancel" }).disabled,
  ).toBe(true);
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Sign in" }).disabled,
  ).toBe(true);
  await act(async () => added.resolve([{ id: "work", name: "Work" }]));
  await screen.findByText("Work");
  await act(async () => initial.resolve([{ id: "old", name: "Old catalog" }]));
  expect(screen.queryByText("Old catalog")).toBeNull();
  expect(screen.getByText("Work")).toBeTruthy();
});

it("clears a catalog error after the automatic reload succeeds", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  vi.spyOn(client, "codexAccounts")
    .mockRejectedValueOnce(new Error("Catalog unavailable"))
    .mockResolvedValue([{ id: "work", name: "Work" }]);
  const view = (available: boolean) => (
    <ChatClientContext value={client}>
      <CodexSystemLogin
        agent={available ? codex : undefined}
        checkAgain={vi.fn()}
      />
    </ChatClientContext>
  );
  const { rerender } = render(view(true));
  await screen.findByText(/Couldn’t list Codex accounts/);
  rerender(view(false));
  rerender(view(true));
  await screen.findByText("Work");
  expect(screen.queryByText(/Couldn’t list Codex accounts/)).toBeNull();
});

it("keeps conflicting names out of browser sign-in and lets the user correct them", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  vi.spyOn(client, "codexAccounts").mockResolvedValue([
    { id: "work", name: "Work" },
  ]);
  const signIn = vi
    .spyOn(client, "signInToCodex")
    .mockResolvedValueOnce("name_in_use")
    .mockResolvedValue("canceled");
  render(
    <ChatClientContext value={client}>
      <CodexSystemLogin agent={codex} checkAgain={vi.fn()} />
    </ChatClientContext>,
  );
  await screen.findByText("Work");
  const add = screen.getByRole("button", { name: "Add account" });
  fireEvent.click(add);
  const field = screen.getByLabelText("Account name");
  const submit = screen.getByRole("button", { name: "Sign in" });
  for (const name of [
    " System   login ",
    " work ",
    "Work\u200B",
    "Wor\u00ADk",
    "Wor\u200Fk",
  ]) {
    fireEvent.change(field, { target: { value: name } });
    expect(field.getAttribute("aria-invalid")).toBe("true");
    fireEvent.submit(field.closest("form")!);
    expect(signIn).not.toHaveBeenCalled();
  }
  fireEvent.change(field, { target: { value: "New elsewhere" } });
  fireEvent.click(submit);
  await screen.findByText(/That name is already in use/);
  expect(field.getAttribute("aria-invalid")).toBe("true");
  fireEvent.change(field, { target: { value: "Work 2" } });
  fireEvent.click(submit);
  await screen.findByText("Sign-in canceled.");
  expect(signIn).toHaveBeenCalledTimes(2);
  expect(document.activeElement).toBe(add);
});

it("allows a released name in the same form after a late catalog arrives", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  type Accounts = Awaited<ReturnType<typeof client.codexAccounts>>;
  let release!: (accounts: Accounts) => void;
  const catalog = new Promise<Accounts>((resolve) => {
    release = resolve;
  });
  vi.spyOn(client, "codexAccounts").mockReturnValue(catalog);
  vi.spyOn(client, "signInToCodex").mockResolvedValue("name_in_use");
  vi.spyOn(client, "removeCodexAccount").mockResolvedValue();
  render(
    <ChatClientContext value={client}>
      <CodexSystemLogin agent={codex} checkAgain={vi.fn()} />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Add account" }));
  const field = screen.getByLabelText("Account name");
  fireEvent.change(field, { target: { value: "Work" } });
  const submit = screen.getByRole("button", { name: "Sign in" });
  fireEvent.click(submit);
  await screen.findByText(/That name is already in use/);
  release([{ id: "work", name: "Work" }]);
  const actions = await screen.findByRole("button", {
    name: "Actions for Work",
  });
  expect(submit.hasAttribute("disabled")).toBe(true);
  fireEvent.keyDown(actions, { key: "ArrowDown" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Remove account" }),
  );
  fireEvent.click(
    within(await screen.findByRole("alertdialog")).getByRole("button", {
      name: "Remove account",
    }),
  );
  await waitFor(() => expect(screen.queryByText("Work")).toBeNull());
  expect(screen.getByLabelText("Account name")).toBe(field);
  expect(submit.hasAttribute("disabled")).toBe(false);
});

it("retries cleanup for an account already removed from the catalog", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  if (!codex) throw new Error("Expected a Codex fixture");
  const id = "617333f5-5f20-4e42-8cc3-075060ffeb96";
  const remove = vi.spyOn(client, "removeCodexAccount");
  const cleanup = vi
    .spyOn(client, "retryCodexCleanup")
    .mockRejectedValueOnce(new Error("files locked"))
    .mockResolvedValueOnce();
  render(
    <ChatClientContext.Provider
      value={{ ...client, pendingCodexCleanup: async () => [id] }}
    >
      <CodexSystemLogin agent={codex} checkAgain={vi.fn()} />
    </ChatClientContext.Provider>,
  );
  const retry = await screen.findByRole("button", { name: "Retry cleanup" });
  expect(screen.queryByRole("button", { name: "Actions for Work" })).toBeNull();
  fireEvent.click(retry);
  await waitFor(() => expect(retry.hasAttribute("disabled")).toBe(false));
  expect(cleanup).toHaveBeenNthCalledWith(1, id);
  fireEvent.click(retry);
  await screen.findByText("Codex account cleanup complete.");
  expect(cleanup).toHaveBeenNthCalledWith(2, id);
  expect(remove).not.toHaveBeenCalled();
});

it("changes the default, retries the named sign-in, and returns focus after removing it", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  if (!codex) throw new Error("Expected a Codex fixture");
  const work = { id: "617333f5-5f20-4e42-8cc3-075060ffeb96", name: "Work" };
  vi.spyOn(client, "codexAccounts").mockResolvedValue([work]);
  const setDefault = vi.spyOn(client, "setCodexDefaultAccount");
  const remove = vi.spyOn(client, "removeCodexAccount");
  const signIn = vi
    .spyOn(client, "signInToCodex")
    .mockResolvedValueOnce("verification_failed")
    .mockResolvedValueOnce("signed_in");
  render(
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin agent={codex} checkAgain={vi.fn()} />
    </ChatClientContext.Provider>,
  );
  const actions = await screen.findByRole("button", {
    name: "Actions for Work",
  });
  actions.focus();
  fireEvent.keyDown(actions, { key: "ArrowDown" });
  const makeDefault = await screen.findByRole("menuitem", {
    name: "Make default",
  });
  await waitFor(() => expect(document.activeElement).toBe(makeDefault));
  fireEvent.keyDown(makeDefault, { key: "Enter" });
  await screen.findByText("Work is the default for new Chats.");
  expect(setDefault).toHaveBeenCalledWith(work.id);
  await waitFor(() => expect(document.activeElement).toBe(actions));

  fireEvent.keyDown(actions, { key: "ArrowDown" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Sign in again" }),
  );
  await screen.findByText(/Use Codex 0\.169\.0 or newer.*System login/);
  fireEvent.click(
    screen.getByRole("button", { name: "Retry sign-in for Work" }),
  );
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Retry sign-in for Work" }),
    ).toBeNull(),
  );
  expect(signIn.mock.calls.map((call) => call[3])).toEqual([work.id, work.id]);
  fireEvent.keyDown(actions, { key: "ArrowDown" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Remove account" }),
  );
  const dialog = await screen.findByRole("alertdialog", {
    name: "Remove Work?",
  });
  const cancel = within(dialog).getByRole("button", { name: "Cancel" });
  await waitFor(() => expect(document.activeElement).toBe(cancel));
  fireEvent.click(cancel);
  await waitFor(() => expect(document.activeElement).toBe(actions));
  expect(remove).not.toHaveBeenCalled();

  fireEvent.keyDown(actions, { key: "ArrowDown" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Remove account" }),
  );
  fireEvent.click(
    within(await screen.findByRole("alertdialog")).getByRole("button", {
      name: "Remove account",
    }),
  );
  await screen.findByText("Work removed.");
  expect(remove).toHaveBeenCalledWith(work.id);
  expect(screen.queryByText("Work")).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Add account" }),
  );
});

it("opens System login readings from the remaining column and lets me refresh", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "codex", name: "Codex", status: "ready", supports_usage: true },
    ],
  });
  const [agent] = await client.harnesses();
  if (!agent) throw new Error("missing Codex fixture");
  const snapshot = (seq: number, used_percent: number): HarnessSnapshot => ({
    seq,
    target_seq: seq,
    harness_id: "codex",
    status: agent,
    usage: {
      generation: 1,
      usage: {
        state: "reported",
        account: null,
        plan: null,
        read_at: Math.floor(Date.now() / 1000),
        windows: [
          { label: "Weekly", scope: "account", resets_at: null, used_percent },
        ],
      },
    },
    catalog: {
      options: null,
      error: null,
      stale: false,
      version: agent.version ?? null,
    },
    paused: false,
    removed: false,
  });
  const freshSnapshot = deferred<HarnessSnapshot>();
  client.harnessSnapshots = async () => [snapshot(1, 20)];
  client.onHarnessSnapshot = () => () => {};
  const harnessesSpy = vi.spyOn(client, "harnesses");
  const refreshTarget = vi
    .spyOn(client, "refreshHarnessTarget")
    .mockRejectedValueOnce(new Error("Temporary failure"))
    .mockReturnValueOnce(freshSnapshot.promise);
  render(
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin agent={agent} checkAgain={vi.fn()} />
    </ChatClientContext.Provider>,
  );
  expect(screen.getByText("Remaining")).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "View usage for System login" }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "System login usage",
  });
  const refresh = within(dialog).getByRole("button", { name: "Force refresh" });
  expect(await within(dialog).findByText("80% left")).toBeTruthy();
  harnessesSpy.mockClear();
  fireEvent.click(refresh);
  expect(await within(dialog).findByRole("alert")).toBeTruthy();
  expect(refreshTarget).toHaveBeenCalledWith("codex", {
    force: true,
    withUsage: true,
  });
  expect(harnessesSpy).not.toHaveBeenCalled();
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Force refresh" }),
  );
  await waitFor(() => expect(within(dialog).queryByRole("alert")).toBeNull());
  const status = within(dialog).getByRole("status");
  expect(status.textContent).toBe("");
  const refreshing = within(dialog).getByRole("button", {
    name: "Refreshing…",
  });
  expect(refreshing.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(refreshing);
  expect(refreshTarget).toHaveBeenCalledTimes(2);
  await act(async () => freshSnapshot.resolve(snapshot(2, 90)));
  expect(status.textContent).toContain(
    "Usage refresh complete. System login, 10% left.",
  );
  expect(status.textContent).not.toContain("Last read");
});

it("announces the reading on a Settings usage control", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "codex", name: "Codex", status: "ready", supports_usage: true },
    ],
  });
  const [agent] = await client.harnesses();
  render(
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin agent={agent} checkAgain={vi.fn()} />
    </ChatClientContext.Provider>,
  );
  expect(
    await screen.findByRole("button", {
      name: "View usage for System login",
      description: /usage|not reported|% left/i,
    }),
  ).toBeTruthy();
});

it("announces scoped named usage from monotonic snapshots and skips invalidated accounts", async () => {
  const early = { id: "4d01a561-e1b2-4599-b6cb-e0afe93e260d", name: "Early" };
  const unchecked = {
    id: "965d1d41-d384-4841-bc7a-25ed040c9aef",
    name: "Unchecked",
  };
  const changed = {
    id: "797d9fd8-e928-47dc-a116-3a0052be8e53",
    name: "Changed",
  };
  const invalidated = {
    id: "21871904-3b37-4073-a96a-e1fda4716b99",
    name: "Invalidated",
  };
  const client = createMockChatClient({
    harnesses: [
      {
        id: "codex",
        name: "Codex",
        status: "ready",
        supports_usage: true,
        usage_generation: 5,
      },
    ],
  });
  const [agent] = await client.harnesses();
  if (!agent) throw new Error("missing Codex fixture");
  const usage10: HarnessUsage = {
    state: "reported",
    account: null,
    plan: null,
    read_at: Math.floor(Date.now() / 1000),
    windows: [
      {
        label: "Weekly",
        scope: "account",
        resets_at: null,
        used_percent: 90,
      },
    ],
  };
  const emptyCatalog = {
    options: null,
    error: null,
    stale: false,
    version: null,
  };
  const snap = (
    account_id: string | undefined,
    target_seq: number,
    status: typeof agent | null,
    usage: HarnessUsage | null,
    seq = target_seq,
  ): HarnessSnapshot => ({
    seq,
    target_seq,
    harness_id: "codex",
    ...(account_id && { account_id }),
    status,
    usage: usage ? { generation: 5, usage } : null,
    catalog: emptyCatalog,
    paused: false,
    removed: false,
  });
  const signedOut = (usage_generation: number) => ({
    ...agent,
    status: "not_signed_in" as const,
    usable: false,
    usage_generation,
  });
  client.trackCodexAccounts = async (ids) =>
    ids.map((account_id) => ({
      harness_id: "codex",
      account_id,
      status: null,
      removed: false,
    }));
  let pushSnapshot:
    Parameters<NonNullable<ChatClient["onHarnessSnapshot"]>>[0] | undefined;
  client.onHarnessSnapshot = (listener) => {
    pushSnapshot = listener;
    return () => {};
  };
  const inflight = new Map<
    string,
    ReturnType<typeof deferred<HarnessSnapshot>>
  >();
  const refreshTarget = vi
    .spyOn(client, "refreshHarnessTarget")
    .mockImplementation(async (_harness_id, options) => {
      const key = options?.accountId ?? "system";
      const d = deferred<HarnessSnapshot>();
      inflight.set(key, d);
      return d.promise;
    });
  function Comparison() {
    useTrackedCodexAccounts([unchecked.id]);
    return (
      <UsageDialog
        system={agent}
        accounts={[early, unchecked, changed, invalidated]}
        usage={{ now: Date.now(), reading: () => undefined }}
        view="all"
        onView={() => {}}
      />
    );
  }
  render(
    <ChatClientContext.Provider value={client}>
      <Comparison />
    </ChatClientContext.Provider>,
  );
  act(() => {
    pushSnapshot?.(snap(early.id, 1, signedOut(4), null, 1));
    pushSnapshot?.(snap(invalidated.id, 1, agent, usage10, 2));
  });
  fireEvent.click(screen.getByRole("button", { name: "Force refresh" }));
  await waitFor(() => expect(refreshTarget).toHaveBeenCalledTimes(5));

  // Push sign-out and invalidations while the Force refresh requests are still in flight.
  act(() => {
    pushSnapshot?.(snap(changed.id, 3, signedOut(6), null, 21));
    pushSnapshot?.(snap(invalidated.id, 3, null, null, 22));
    pushSnapshot?.(snap(undefined, 2, null, null, 19));
  });
  await act(async () => {
    inflight.get(early.id)?.resolve(snap(early.id, 2, agent, usage10, 20));
    inflight
      .get(unchecked.id)
      ?.resolve(snap(unchecked.id, 2, agent, usage10, 20));
    // Stale lower target_seq replies must not override the newer pushed sign-out/invalidation.
    inflight.get(changed.id)?.resolve(snap(changed.id, 2, agent, usage10, 10));
    inflight
      .get(invalidated.id)
      ?.resolve(snap(invalidated.id, 2, agent, usage10, 11));
    inflight.get("system")?.resolve(snap(undefined, 1, agent, usage10, 12));
  });
  const status = await waitFor(() => {
    const el = screen.getByRole("status");
    expect(el.textContent).toContain("Usage refresh complete.");
    return el;
  });
  expect(status.textContent).toContain("Early, 10% left.");
  expect(status.textContent).toContain("Unchecked, 10% left.");
  expect(status.textContent).toContain("Changed, Not signed in.");
  expect(status.textContent).toContain("Invalidated, Sign-in not checked.");
  expect(status.textContent).toContain("System login, Sign-in not checked.");
});

it("disables colliding sign-in actions during named OAuth while allowing unrelated removal", async () => {
  const client = createMockChatClient();
  const codex = (await client.harnesses()).find(
    (agent) => agent.id === "codex",
  );
  if (!codex) throw new Error("Expected a Codex fixture");
  const accountA = {
    id: "00000000-0000-4000-8000-000000000001",
    name: "Account A",
  };
  const accountB = {
    id: "00000000-0000-4000-8000-000000000002",
    name: "Account B",
  };
  vi.spyOn(client, "codexAccounts").mockResolvedValue([accountA, accountB]);
  vi.spyOn(client, "codexDefaultAccount").mockResolvedValue(null);
  client.trackCodexAccounts = async () => [
    {
      harness_id: "codex",
      account_id: accountA.id,
      status: {
        ...codex,
        account_id: accountA.id,
        status: "not_signed_in",
        usable: false,
      },
      removed: false,
    },
    {
      harness_id: "codex",
      account_id: accountB.id,
      status: {
        ...codex,
        account_id: accountB.id,
        status: "not_signed_in",
        usable: false,
      },
      removed: false,
    },
  ];
  const signInPending = deferred<"signed_in">();
  vi.spyOn(client, "signInToCodex").mockReturnValue(signInPending.promise);

  render(
    <ChatClientContext.Provider value={client}>
      <CodexSystemLogin agent={codex} checkAgain={() => {}} />
    </ChatClientContext.Provider>,
  );

  const signInA = await screen.findByRole("button", {
    name: "Sign in for Account A",
  });
  const signInB = await screen.findByRole("button", {
    name: "Sign in for Account B",
  });
  const addAccount = screen.getByRole("button", { name: "Add account" });

  fireEvent.click(signInA);
  fireEvent.click(signInA);
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "Cancel sign-in for Account A" }),
    ).toBeTruthy(),
  );
  expect(addAccount.hasAttribute("disabled")).toBe(true);
  expect(signInB.hasAttribute("disabled")).toBe(true);

  const actionsA = screen.getByRole("button", {
    name: "Actions for Account A",
  });
  fireEvent.keyDown(actionsA, { key: "ArrowDown" });
  const removeA = await screen.findByRole("menuitem", {
    name: "Remove account",
  });
  expect(removeA.getAttribute("aria-disabled")).toBe("true");
  fireEvent.keyDown(removeA, { key: "Escape" });

  const actionsB = screen.getByRole("button", {
    name: "Actions for Account B",
  });
  fireEvent.keyDown(actionsB, { key: "ArrowDown" });
  const removeB = await screen.findByRole("menuitem", {
    name: "Remove account",
  });
  expect(removeB.getAttribute("aria-disabled")).toBeNull();
  fireEvent.keyDown(removeB, { key: "Escape" });

  await act(async () => {
    signInPending.resolve("signed_in");
  });
  await waitFor(() => expect(addAccount.hasAttribute("disabled")).toBe(false));
  expect(signInB.hasAttribute("disabled")).toBe(false);
});
