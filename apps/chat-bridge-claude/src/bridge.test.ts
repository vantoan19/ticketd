import { ChildProcess, spawn } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { PassThrough } from "node:stream";
import type {
  CanUseTool,
  Options,
  PermissionResult,
  PermissionUpdate,
  SDKUserMessage,
} from "@anthropic-ai/claude-agent-sdk";
import { describe, expect, it, vi } from "vitest";
import { createBridge, type QueryFn } from "./bridge";
import {
  SDK_CLAUDE_CODE_VERSION,
  SDK_VERSION,
  type BridgeEvent,
} from "./protocol";

vi.mock("node:child_process", async (importOriginal) => {
  const original = await importOriginal<typeof import("node:child_process")>();
  return { ...original, spawn: vi.fn(original.spawn) };
});

const CWD = process.platform === "win32" ? "C:\\work" : "/work";
const CLAUDE =
  process.platform === "win32" ? "C:\\bin\\claude.exe" : "/bin/claude";

/** Lets queued promise callbacks and async-iterator steps run. */
const settle = () => new Promise((resolve) => setImmediate(resolve));

/** What the next query's `initializationResult()` lists as models. */
let initModels: unknown[] = [];
/** What the next query's `initializationResult()` lists as slash commands. */
let initCommands: unknown[] = [];

/** A scripted stand-in for one SDK `query()` handle. No process is started. */
class FakeQuery {
  readonly options: Options;
  closed = false;
  interrupts = 0;
  interruptReply:
    { still_queued: string[]; cancelled?: string[] } | undefined | Error =
    undefined;
  interruptOptions: Array<{ cancelQueued?: boolean } | undefined> = [];
  /** Uuids `cancelAsyncMessage` was asked to drop, and the ones it reports dropped. */
  asyncCancels: string[] = [];
  cancellable = new Set<string>();
  private readonly input: AsyncIterator<SDKUserMessage>;
  private readonly output: Array<IteratorResult<unknown> | Error> = [];
  private wake: (() => void) | undefined;

  constructor(prompt: AsyncIterable<SDKUserMessage>, options: Options) {
    this.options = options;
    this.input = prompt[Symbol.asyncIterator]();
  }

  /** The SDK's input reader taking the next message, as its transport would. */
  async readInput(): Promise<SDKUserMessage> {
    const next = await this.input.next();
    if (next.done) throw new Error("input stream ended");
    return next.value;
  }

  push(message: unknown) {
    this.output.push({ done: false, value: message });
    this.wake?.();
  }

  /** The Claude Code process exiting: the output iterator throws. */
  crash(error: Error) {
    this.output.push(error);
    this.wake?.();
  }

  askPermission(
    toolName: string,
    input: Record<string, unknown>,
    extra: Partial<Parameters<CanUseTool>[2]> = {},
  ) {
    const abort = new AbortController();
    const canUseTool = this.options.canUseTool;
    if (!canUseTool) throw new Error("bridge did not register canUseTool");
    let settled: PermissionResult | null | undefined;
    const result = canUseTool(toolName, input, {
      signal: abort.signal,
      toolUseID: "toolu_1",
      requestId: "native-1",
      ...extra,
    }).then((value) => (settled = value));
    return { abort, result, settled: () => settled };
  }

  async cancelAsyncMessage(uuid: string) {
    this.asyncCancels.push(uuid);
    return this.cancellable.has(uuid);
  }

  async interrupt(options?: { cancelQueued?: boolean }) {
    this.interruptOptions.push(options);
    this.interrupts += 1;
    if (this.interruptReply instanceof Error) throw this.interruptReply;
    return this.interruptReply;
  }

  stopped: string[] = [];
  /** `stopTask`'s answer: undefined, or an error it throws. */
  stopTaskError: Error | undefined;
  stopTask = async (taskId: string) => {
    if (this.stopTaskError) throw this.stopTaskError;
    this.stopped.push(taskId);
  };

  requests: unknown[] = [];
  /** `request`'s answer: a response payload, or an error it throws. */
  requestReply: unknown = { output: "", total_bytes: 0, truncated: false };
  request = async (inner: unknown) => {
    this.requests.push(inner);
    if (this.requestReply instanceof Error) throw this.requestReply;
    return { response: this.requestReply };
  };

  async initializationResult() {
    return {
      claude_code_version: "2.1.322",
      models: initModels,
      commands: initCommands,
      account: { subscriptionType: "max", tokenSource: "claude.ai" },
    };
  }

  settingsApplied: unknown[] = [];
  settingError: Error | undefined;
  contextUsage: unknown = undefined;

  async setModel(model?: string) {
    if (this.settingError) throw this.settingError;
    this.settingsApplied.push({ model });
  }

  async setPermissionMode(mode: string) {
    this.settingsApplied.push({ mode });
  }

  async applyFlagSettings(settings: Record<string, unknown>) {
    this.settingsApplied.push(settings);
  }

  async getContextUsage() {
    return this.contextUsage;
  }

  close() {
    this.closed = true;
    this.output.push({ done: true, value: undefined });
    this.wake?.();
  }

  [Symbol.asyncIterator](): AsyncIterator<unknown> {
    return {
      next: async () => {
        while (this.output.length === 0) {
          await new Promise<void>((resolve) => (this.wake = resolve));
        }
        const next = this.output.shift();
        if (next instanceof Error) throw next;
        return next ?? { done: true, value: undefined };
      },
    };
  }
}

function harness(
  writable: () => Promise<void> = async () => {},
  configureQuery: (fake: FakeQuery) => FakeQuery = (fake) => fake,
) {
  const events: BridgeEvent[] = [];
  const queries: FakeQuery[] = [];
  const diagnostics: string[] = [];
  const query: QueryFn = ({ prompt, options }) => {
    const fake = configureQuery(new FakeQuery(prompt, options));
    queries.push(fake);
    return fake;
  };
  const bridge = createBridge({
    query,
    emit: (event) => events.push(event),
    diagnostic: (text) => diagnostics.push(text),
    readClaudeVersion: async () => "2.1.322 (Claude Code)",
    writable,
  });
  let nextId = 0;
  const send = async (command: Record<string, unknown>) => {
    bridge.handleLine(JSON.stringify({ id: `c${++nextId}`, ...command }));
    await settle();
  };
  const open = async (generation = 1, extra: Record<string, unknown> = {}) => {
    await send({
      cmd: "open",
      generation,
      cwd: CWD,
      claude_executable: CLAUDE,
      ...extra,
    });
    const fake = queries.at(-1);
    if (!fake) throw new Error("open did not create a query");
    return fake;
  };
  const named = <E extends BridgeEvent["event"]>(name: E) =>
    events.filter(
      (event): event is Extract<BridgeEvent, { event: E }> =>
        event.event === name,
    );
  return { bridge, diagnostics, events, queries, send, open, named };
}

const submit = (
  submission_id: string,
  extra: Record<string, unknown> = {},
) => ({
  cmd: "submit",
  generation: 1,
  submission_id,
  text: `text of ${submission_id}`,
  ...extra,
});

const result = (uuids: string[] | undefined, extra: object = {}) => ({
  type: "result",
  subtype: "success",
  is_error: false,
  result: "done",
  num_turns: 1,
  duration_ms: 5,
  stop_reason: "end_turn",
  session_id: "native-session",
  ...(uuids
    ? { user_message_uuid: uuids.at(-1), user_message_uuids: uuids }
    : {}),
  ...extra,
});

describe("hello and inspect", () => {
  it("pins the SDK versions it reports to the installed package", () => {
    const require = createRequire(import.meta.url);
    const sdkEntry = require.resolve("@anthropic-ai/claude-agent-sdk");
    const installed = JSON.parse(
      readFileSync(join(dirname(sdkEntry), "package.json"), "utf8"),
    ) as { version: string; claudeCodeVersion: string };
    expect(SDK_VERSION).toBe(installed.version);
    expect(SDK_CLAUDE_CODE_VERSION).toBe(installed.claudeCodeVersion);
  });

  it("answers hello without creating a session", async () => {
    const h = harness();
    await h.send({ cmd: "hello", protocol: 1 });
    expect(h.events).toEqual([
      {
        v: 1,
        event: "hello",
        id: "c1",
        protocol: 1,
        managed_process_markers: 2,
        sdk_version: "0.3.322",
        sdk_claude_code_version: "2.1.322",
      },
    ]);
    expect(h.queries).toHaveLength(0);
  });

  it("rejects a protocol version it does not speak", async () => {
    const h = harness();
    await h.send({ cmd: "hello", protocol: 2 });
    expect(h.events[0]).toMatchObject({
      event: "command_rejected",
      id: "c1",
      code: "unsupported_protocol",
    });
  });

  it("reports whether the installed Claude Code matches the SDK's version", async () => {
    const h = harness();
    await h.send({ cmd: "inspect", claude_executable: CLAUDE });
    expect(h.events[0]).toMatchObject({
      event: "inspection",
      claude_executable: CLAUDE,
      claude_version: "2.1.322",
      pairing: "matched",
      error: null,
    });
    expect(h.queries).toHaveLength(0);
  });
});

describe("options", () => {
  it("lists the models with a session that is never prompted, then closes it", async () => {
    const h = harness();
    initModels = [
      {
        value: "default",
        displayName: "Default",
        description: "Opus 5.5",
        supportedEffortLevels: ["low", "high"],
      },
    ];
    await h.send({ cmd: "options", claude_executable: CLAUDE });
    initModels = [];

    const [fake] = h.queries;
    expect(fake?.closed).toBe(true);
    expect(fake?.options).toMatchObject({
      pathToClaudeCodeExecutable: CLAUDE,
      persistSession: false,
      settings: { disableAllHooks: true },
    });
    expect(h.named("options")).toEqual([
      expect.objectContaining({
        error: null,
        account: expect.objectContaining({ subscription_type: "max" }),
        models: [
          expect.objectContaining({
            value: "default",
            effort_levels: ["low", "high"],
          }),
        ],
      }),
    ]);
    // Nothing was handed to the SDK as a message.
    expect(h.named("input_handed_to_sdk")).toHaveLength(0);
  });
});

describe("usage", () => {
  it("reads plan windows before delivering any input to Claude Code", async () => {
    const usage = vi.fn(async () => ({
      subscription_type: "max",
      rate_limits_available: true,
      rate_limits: {
        five_hour: { utilization: 64, resets_at: "2026-11-29T09:00:00Z" },
        seven_day: { utilization: 31.5, resets_at: null },
        model_scoped: [
          {
            display_name: "Fable",
            model_id: "claude-fable-5",
            utilization: 12,
          },
          {
            display_name: "Fable",
            model_id: "claude-fable-6",
            utilization: 45,
          },
        ],
      },
      session: { total_cost_usd: 0 },
      behaviors: { private: "unused" },
    }));
    let input: Promise<unknown> | undefined;
    const h = harness(undefined, (fake) => {
      input = fake.readInput().catch(() => "stream closed without input");
      return Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "max",
          organization: "unused",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: usage,
      });
    });
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toEqual([
      {
        v: 1,
        id: "c1",
        event: "usage",
        state: "reported",
        account: "sample@example.com",
        plan: "Max",
        windows: [
          {
            label: "Session",
            used_percent: 64,
            resets_at: 1795942800,
            scope: "account",
          },
          {
            label: "Weekly",
            used_percent: 31.5,
            resets_at: null,
            scope: "account",
          },
          {
            label: "Fable weekly",
            used_percent: 12,
            resets_at: null,
            scope: { model: "claude-fable-5" },
          },
          {
            label: "Fable weekly",
            used_percent: 45,
            resets_at: null,
            scope: { model: "claude-fable-6" },
          },
        ],
      },
    ]);
    expect(usage).toHaveBeenCalledWith({ skipBehaviors: true });
    expect(h.queries[0]?.closed).toBe(true);
    expect(await input).toBe("stream closed without input");
  });

  it("reports no windows when this SDK is missing the experimental method", async () => {
    const h = harness();
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toMatchObject([
      { state: "not_reported", windows: [] },
    ]);
    expect(h.queries[0]?.closed).toBe(true);
  });

  it("keeps only reported windows and prefers the named model bucket", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET:
          async () => ({
            subscription_type: "pro",
            rate_limits_available: true,
            rate_limits: {
              five_hour: { utilization: null },
              seven_day: { utilization: -5 },
              seven_day_sonnet: { utilization: 100 },
              seven_day_opus: { utilization: 101 },
              model_scoped: [
                {
                  display_name: "Sonnet",
                  utilization: 83,
                  resets_at: "2026-11-29T12:00:00+03:00",
                },
                {
                  display_name: "Fable",
                  utilization: 0,
                  resets_at: "tomorrow",
                },
                { display_name: " ", utilization: 100 },
              ],
            },
          }),
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toMatchObject([
      {
        state: "reported",
        account: null,
        plan: "Pro",
        windows: [
          { label: "Sonnet weekly", used_percent: 83, resets_at: 1795942800 },
          { label: "Fable weekly", used_percent: 0, resets_at: null },
        ],
      },
    ]);
  });

  it("keeps account metadata when the signed-in plan does not report limits", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "team",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET:
          async () => ({
            rate_limits_available: false,
            rate_limits: null,
          }),
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toMatchObject([
      {
        state: "not_reported",
        account: "sample@example.com",
        plan: "Team",
        windows: [],
      },
    ]);
  });

  it("keeps the verified account when usage fails without forwarding the SDK error", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "verified@example.com",
          subscriptionType: "team",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: async () => {
          throw new Error("The request failed for sample@example.com");
        },
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toEqual([
      {
        v: 1,
        event: "usage",
        id: "c1",
        state: "unavailable",
        account: "verified@example.com",
        plan: "Team",
        windows: [],
      },
    ]);
    expect(h.queries[0]?.closed).toBe(true);
  });

  it("reports signed_out when accountInfo indicates no token or subscription", async () => {
    const usage = vi.fn(async () => ({
      rate_limits_available: false,
      rate_limits: null,
    }));
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          apiProvider: "firstParty",
          apiKeySource: "none",
          tokenSource: "none",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: usage,
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toEqual([
      {
        v: 1,
        event: "usage",
        id: "c1",
        state: "signed_out",
        account: null,
        plan: null,
        windows: [],
      },
    ]);
  });

  it("preserves signed_out when usage throws", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          apiProvider: "firstParty",
          apiKeySource: "none",
          tokenSource: "none",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: async () => {
          throw new Error("unauthorized");
        },
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toMatchObject([
      { state: "signed_out", account: null, plan: null, windows: [] },
    ]);
  });

  it("matches plan keys across spaces, underscores, and hyphens", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "Claude Pro_Max",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET:
          async () => ({
            subscription_type: "claude-pro-max",
            rate_limits_available: true,
            rate_limits: {
              five_hour: { utilization: 25, resets_at: "2026-11-29T09:00:00Z" },
            },
          }),
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toMatchObject([
      {
        state: "reported",
        windows: [{ label: "Session", used_percent: 25 }],
      },
    ]);
  });

  it("matches display subscription labels from accountInfo against short usage plan names", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "Claude Max",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET:
          async () => ({
            subscription_type: "max",
            rate_limits_available: true,
            rate_limits: {
              five_hour: {
                utilization: 42,
                resets_at: "2026-11-29T09:00:00Z",
              },
            },
          }),
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toEqual([
      {
        v: 1,
        id: "c1",
        event: "usage",
        state: "reported",
        account: "sample@example.com",
        plan: "Max",
        windows: [
          {
            label: "Session",
            used_percent: 42,
            resets_at: 1795942800,
            scope: "account",
          },
        ],
      },
    ]);
  });

  it("marks usage unavailable when accountInfo and usage report different plans", async () => {
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "Claude Pro",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET:
          async () => ({
            subscription_type: "max",
            rate_limits_available: true,
            rate_limits: {
              five_hour: { utilization: 10, resets_at: null },
            },
          }),
      }),
    );
    await h.send({ cmd: "usage", claude_executable: CLAUDE });
    expect(h.named("usage")).toEqual([
      {
        v: 1,
        id: "c1",
        event: "usage",
        state: "unavailable",
        account: null,
        plan: null,
        windows: [],
      },
    ]);
  });
});

describe("probe", () => {
  it("reads models, account, and usage in one SDK query", async () => {
    initModels = [
      {
        value: "default",
        displayName: "Default",
        description: "Opus",
        supportedEffortLevels: ["medium", "high"],
      },
    ];
    const usage = vi.fn(async () => ({
      subscription_type: "claude_max",
      rate_limits_available: true,
      rate_limits: {
        five_hour: { utilization: 40, resets_at: "2026-11-29T09:00:00Z" },
      },
    }));
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "Claude Max",
          tokenSource: "oauth",
          apiKeySource: "none",
          apiProvider: "firstParty",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: usage,
      }),
    );
    await h.send({
      cmd: "probe",
      claude_executable: CLAUDE,
      include_usage: true,
    });
    initModels = [];
    expect(h.queries).toHaveLength(1);
    expect(h.queries[0]?.closed).toBe(true);
    h.queries[0]?.options.stderr?.("sensitive-email@example.com");
    expect(h.diagnostics).toHaveLength(0);
    expect(h.named("probe")).toMatchObject([
      {
        event: "probe",
        error: null,
        models: [
          expect.objectContaining({
            value: "default",
            effort_levels: ["medium", "high"],
          }),
        ],
        account: {
          subscription_type: "Claude Max",
          token_source: "oauth",
          api_key_source: "none",
          api_provider: "firstParty",
        },
        usage: {
          state: "reported",
          account: "sample@example.com",
          windows: [{ label: "Session", used_percent: 40 }],
        },
      },
    ]);
  });

  it("reports the handoff account without asking for rate limits", async () => {
    const usage = vi.fn(async () => ({ rate_limits_available: false }));
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          email: "sample@example.com",
          subscriptionType: "Claude Max",
          tokenSource: "oauth",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: usage,
      }),
    );
    await h.send({
      cmd: "probe",
      claude_executable: CLAUDE,
      include_usage: true,
      include_rate_limits: false,
    });
    expect(usage).not.toHaveBeenCalled();
    expect(h.named("probe")).toMatchObject([
      { usage: { state: "not_reported", account: "sample@example.com" } },
    ]);
  });

  it("skips usage RPC when probe sees a signed_out account", async () => {
    const usage = vi.fn(async () => ({ rate_limits_available: false }));
    const h = harness(undefined, (fake) =>
      Object.assign(fake, {
        accountInfo: async () => ({
          tokenSource: "none",
          apiKeySource: "none",
          apiProvider: "firstParty",
        }),
        usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: usage,
      }),
    );
    await h.send({ cmd: "probe", claude_executable: CLAUDE });
    expect(usage).not.toHaveBeenCalled();
    expect(h.named("probe")).toMatchObject([
      {
        usage: { state: "signed_out", account: null, plan: null, windows: [] },
      },
    ]);
  });

  it("suppresses stderr when include_usage is false and sanitizes errors when true", async () => {
    const hNoUsage = harness();
    await hNoUsage.send({
      cmd: "probe",
      claude_executable: CLAUDE,
      include_usage: false,
    });
    hNoUsage.queries[0]?.options.stderr?.("secret@example.com");
    expect(hNoUsage.diagnostics).toHaveLength(0);

    const hErr = harness(undefined, (fake) =>
      Object.assign(fake, {
        initializationResult: async () => {
          throw new Error("failed for secret@example.com");
        },
      }),
    );
    await hErr.send({
      cmd: "probe",
      claude_executable: CLAUDE,
      include_usage: true,
    });
    const [event] = hErr.named("probe");
    expect(event).toMatchObject({
      error: "Claude Code could not complete the probe",
    });
    expect(JSON.stringify(event)).not.toContain("secret@example.com");
  });
});

describe("rate_limit_event", () => {
  it("emits a structured rate_limit event instead of sdk_message_unmapped", async () => {
    const h = harness();
    await h.send({
      cmd: "open",
      generation: 1,
      cwd: CWD,
      claude_executable: CLAUDE,
    });
    h.queries[0]?.push({
      type: "rate_limit_event",
      rate_limit_info: {
        status: "allowed_warning",
        rateLimitType: "five_hour",
        utilization: 0.82,
        resetsAt: 1795942800,
        isUsingOverage: false,
      },
    });
    await vi.waitFor(() => expect(h.named("rate_limit")).toHaveLength(1));
    expect(h.named("rate_limit")).toEqual([
      {
        v: 1,
        event: "rate_limit",
        generation: 1,
        status: "allowed_warning",
        rate_limit_type: "five_hour",
        utilization: 0.82,
        resets_at: 1795942800,
        is_using_overage: false,
      },
    ]);
    expect(h.named("sdk_message_unmapped")).toHaveLength(0);
    await h.send({ cmd: "close", generation: 1 });
  });
});

describe("open", () => {
  it.each([
    ["a@example.test", false],
    ["b@example.test", false],
    [undefined, false],
    [undefined, true],
  ])(
    "reports the opened session's account (%s, signed out: %s) before reporting initialization",
    async (email, signedOut) => {
      const preflight = {
        email: "a@example.test",
        subscriptionType: "Claude Max",
        tokenSource: "oauth",
      };
      const opened = signedOut
        ? { tokenSource: "none" }
        : { tokenSource: "oauth", ...(email !== undefined && { email }) };
      let sendAccount!: (account: typeof opened) => void;
      const answer = new Promise<typeof opened>((resolve) => {
        sendAccount = resolve;
      });
      const queryAccount = vi.fn(() => answer);
      const h = harness(undefined, (fake) =>
        Object.assign(fake, {
          accountInfo:
            fake.options.cwd === CWD ? queryAccount : async () => preflight,
        }),
      );
      await h.send({
        cmd: "probe",
        claude_executable: CLAUDE,
        include_usage: true,
        include_rate_limits: false,
      });
      expect(h.named("probe")).toMatchObject([
        { usage: { account: preflight.email } },
      ]);

      const fake = await h.open(1, { read_opening_account: true });
      expect(h.queries).toHaveLength(2);
      expect(fake.options.settingSources).toEqual(["user", "project", "local"]);
      expect(queryAccount).toHaveBeenCalledOnce();
      expect(h.named("session_initialized")).toHaveLength(0);
      sendAccount(opened);
      await settle();

      expect(h.named("session_initialized")).toMatchObject([
        { opening_account: { email: email ?? null, signed_out: signedOut } },
      ]);
      expect(h.named("input_handed_to_sdk")).toHaveLength(0);
      expect(h.diagnostics).toEqual([]);
    },
  );

  it("opens a new session with New Chat's picks", async () => {
    const h = harness();
    const fake = await h.open(1, {
      model: "sonnet",
      effort: "high",
      permission_mode: "acceptEdits",
    });
    expect(fake.options).toMatchObject({
      model: "sonnet",
      effort: "high",
      permissionMode: "acceptEdits",
    });
  });

  it("opens in full access when the person picked it", async () => {
    const fake = await harness().open(1, {
      permission_mode: "bypassPermissions",
    });
    expect(fake.options).toMatchObject({
      permissionMode: "bypassPermissions",
      allowDangerouslySkipPermissions: true,
    });
  });

  it("starts the user's Claude Code with native settings and permissions intact", async () => {
    const h = harness();
    const fake = await h.open(1, { resume_session_id: "native-session" });
    expect(fake.options).toMatchObject({
      cwd: CWD,
      pathToClaudeCodeExecutable: CLAUDE,
      resume: "native-session",
      settingSources: ["user", "project", "local"],
      systemPrompt: { type: "preset", preset: "claude_code" },
      includePartialMessages: true,
    });
    // Full access can be chosen later in the session; it is not in effect.
    expect(fake.options.allowDangerouslySkipPermissions).toBe(true);
    // Left to Claude Code's own configuration, never overridden by the bridge.
    for (const untouched of [
      "permissionMode",
      "spawnClaudeCodeProcess",
      "mcpServers",
      "strictMcpConfig",
      "hooks",
      "plugins",
      "skills",
      "tools",
      "allowedTools",
      "disallowedTools",
    ]) {
      expect(fake.options).not.toHaveProperty(untouched);
    }
    // Artifacts are on, as in the terminal: Claude Code leaves them off for an
    // SDK host otherwise. The rest of the environment is the bridge's own.
    expect(fake.options.env).toEqual({
      ...process.env,
      CLAUDE_CODE_ARTIFACT: process.env.CLAUDE_CODE_ARTIFACT ?? "1",
    });
    expect(h.named("session_opened")).toHaveLength(1);
    expect(h.named("session_initialized")[0]).toMatchObject({
      generation: 1,
      claude_code_version: "2.1.322",
    });
  });

  it("publishes the managed native PID before the SDK takes the child", async () => {
    const directory = mkdtempSync(join(tmpdir(), "ticketd-claude-"));
    const marker = join(
      directory,
      `child-429c8548-b66a-48b4-975f-42fdb685e1d5.${"a".repeat(64)}.${"b".repeat(32)}`,
    );
    try {
      const h = harness();
      const fake = await h.open(1, {
        cwd: directory,
        claude_executable: process.execPath,
        managed_process_markers: [marker],
      });
      const spawn = fake.options.spawnClaudeCodeProcess;
      expect(spawn).toBeTypeOf("function");
      if (!spawn) throw new Error("missing managed spawn hook");
      expect(existsSync(marker)).toBe(false);
      const child = spawn({
        command: process.execPath,
        args: [
          "-e",
          "console.error('native diagnostic'); process.stdin.resume();",
        ],
        cwd: directory,
        env: process.env,
        signal: new AbortController().signal,
      });
      try {
        expect(readFileSync(marker).readUInt32LE()).toBe(
          "pid" in child ? child.pid : undefined,
        );
        await vi.waitFor(() =>
          expect(h.diagnostics.join("")).toContain("native diagnostic"),
        );
      } finally {
        const exited = new Promise<void>((resolve) =>
          child.once("exit", () => resolve()),
        );
        child.kill("SIGKILL");
        await exited;
      }
      expect(() => readFileSync(marker)).toThrow(/ENOENT/);
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("refuses an indirect managed launch before reserving a marker", async () => {
    const directory = mkdtempSync(join(tmpdir(), "ticketd-claude-"));
    const marker = join(
      directory,
      "child-83e98cc5-7cc8-478c-aad9-3f55c9ffbcd1",
    );
    const executable = join(directory, "claude.js");
    try {
      const h = harness(undefined, (fake) => {
        fake.options.spawnClaudeCodeProcess?.({
          command: process.execPath,
          args: [executable],
          cwd: directory,
          env: process.env,
          signal: new AbortController().signal,
        });
        return fake;
      });
      await h.send({
        cmd: "open",
        generation: 1,
        cwd: directory,
        claude_executable: executable,
        managed_process_markers: [marker],
      });
      expect(h.named("command_rejected")[0]).toMatchObject({
        message: expect.stringContaining(
          "Install Claude Code with the native installer",
        ),
      });
      expect(h.named("session_opened")).toHaveLength(0);
      expect(existsSync(marker)).toBe(false);
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("retires the reservation when the OS refuses native spawn with EAGAIN", async () => {
    const directory = mkdtempSync(join(tmpdir(), "ticketd-claude-"));
    const marker = join(
      directory,
      "child-9875a8a2-ee84-4ccb-9ed2-54ed99b72b04",
    );
    const child = Object.assign(new ChildProcess(), {
      stderr: new PassThrough(),
    });
    vi.mocked(spawn).mockReturnValueOnce(child);
    try {
      const fake = await harness().open(1, {
        cwd: directory,
        claude_executable: process.execPath,
        managed_process_markers: [marker],
      });
      expect(() =>
        fake.options.spawnClaudeCodeProcess?.({
          command: process.execPath,
          args: [],
          cwd: directory,
          env: process.env,
          signal: new AbortController().signal,
        }),
      ).toThrow(/did not report a process ID/);
      expect(readFileSync(marker)).toHaveLength(0);
      child.emit(
        "error",
        Object.assign(new Error("spawn EAGAIN"), { code: "EAGAIN" }),
      );
      expect(existsSync(marker)).toBe(false);
    } finally {
      vi.mocked(spawn).mockReset();
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("keeps the reservation when PID publication fails until native exit", async () => {
    const directory = mkdtempSync(join(tmpdir(), "ticketd-claude-"));
    const filename = "child-7d033adf-ae1c-4923-a354-2998478447ce";
    const marker = join(directory, filename);
    // A pre-existing temporary file prevents atomic publication of the PID.
    writeFileSync(join(directory, `.${filename}.pid`), "");
    try {
      let reservedAtFailure: boolean | undefined;
      const h = harness(undefined, (fake) => {
        try {
          fake.options.spawnClaudeCodeProcess?.({
            command: process.execPath,
            args: ["-e", "process.stdin.resume();"],
            cwd: directory,
            env: process.env,
            signal: new AbortController().signal,
          });
        } catch (cause) {
          reservedAtFailure = readFileSync(marker).length === 0;
          throw cause;
        }
        return fake;
      });
      await h.send({
        cmd: "open",
        generation: 1,
        cwd: directory,
        claude_executable: process.execPath,
        managed_process_markers: [marker],
      });
      expect(reservedAtFailure).toBe(true);
      expect(h.named("command_rejected")[0]).toMatchObject({
        message: expect.stringContaining(
          "Could not record Claude Code worktree usage",
        ),
      });
      expect(h.named("session_opened")).toHaveLength(0);
      await vi.waitFor(() => expect(existsSync(marker)).toBe(false));
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("keeps the person's own CLAUDE_CODE_ARTIFACT", async () => {
    vi.stubEnv("CLAUDE_CODE_ARTIFACT", "0");
    try {
      const fake = await harness().open(1);
      expect(fake.options.env?.CLAUDE_CODE_ARTIFACT).toBe("0");
    } finally {
      vi.unstubAllEnvs();
    }
  });

  it("turns auto memory off for a saved Agent's session only", async () => {
    const agent = await harness().open(1, { isolate_memory: true });
    const ordinary = await harness().open(1);

    expect(agent.options.env?.CLAUDE_CODE_DISABLE_AUTO_MEMORY).toBe("1");
    expect(ordinary.options.env).not.toHaveProperty(
      "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
      "1",
    );
  });

  it("never runs an unattended session in full access", async () => {
    const fake = await harness().open(1, {
      permission_mode: "bypassPermissions",
      unattended: { allowed_tools: [], disallowed_tools: [], max_turns: 5 },
    });
    expect(fake.options.permissionMode).toBe("dontAsk");
    expect(fake.options).not.toHaveProperty("allowDangerouslySkipPermissions");
  });

  it("runs an unattended session without asking and denies what is not allowed", async () => {
    const h = harness();
    const fake = await h.open(1, {
      unattended: {
        model: "claude-test",
        allowed_tools: ["Read", "Bash(ticketd:*)"],
        disallowed_tools: ["Edit", "Write"],
        max_turns: 40,
      },
    });
    expect(fake.options).toMatchObject({
      permissionMode: "dontAsk",
      allowedTools: ["Read", "Bash(ticketd:*)"],
      disallowedTools: ["Edit", "Write"],
      maxTurns: 40,
      model: "claude-test",
    });
    expect(fake.options).not.toHaveProperty("allowDangerouslySkipPermissions");
    // None of the person's user, project or local settings are loaded, so an allow
    // rule there cannot widen what the agent may do.
    expect(fake.options.settingSources).toEqual([]);
    // L32: no MCP server, claude.ai connector or skill of the person's either.
    expect(fake.options).toMatchObject({
      mcpServers: {},
      strictMcpConfig: true,
      skills: [],
    });
    // L1: the environment is the bridge's own, with the ticketd CLI on PATH, since
    // the SDK replaces the environment when `env` is given.
    expect(fake.options.env).toEqual({
      ...process.env,
      ENABLE_CLAUDEAI_MCP_SERVERS: "false",
    });

    // A request that still reaches the bridge is denied here, never sent to the host.
    const asked = fake.askPermission("Bash", { command: "rm -rf build" });
    await expect(asked.result).resolves.toMatchObject({ behavior: "deny" });
    expect(h.named("permission_request")).toHaveLength(0);
  });

  it("keeps an unattended agent's file tools inside its folder (#387 3B1)", async () => {
    const h = harness();
    const fake = await h.open(1, {
      unattended: { allowed_tools: [], disallowed_tools: [], max_turns: 5 },
    });
    // Claude Code then refuses file-tool reads and writes outside the working
    // directory in every mode, whatever an allow rule says, and adds none.
    expect(fake.options.settings).toEqual({
      permissions: {
        blockReadsOutsideWorkingDirectories: true,
        blockWritesOutsideWorkingDirectories: true,
      },
    });
    expect(fake.options).not.toHaveProperty("additionalDirectories");

    // A person's Chat keeps their own settings.
    const person = await harness().open(1);
    expect(person.options).not.toHaveProperty("settings");
  });

  it.each([
    ["/private/var/T/scratch/c1", "Edit(//private/var/T/scratch/c1/**)"],
    ["C:\\Users\\me\\Temp\\c1", "Edit(//c/Users/me/Temp/c1/**)"],
  ])(
    "lets the agent write in its scratchpad %s without asking",
    async (scratchpad, rule) => {
      const person = await harness().open(1, { scratchpad });
      expect(person.options.additionalDirectories).toEqual([scratchpad]);
      expect(person.options.allowedTools).toEqual([rule]);
      // Nothing is saved to the person's settings or changes their mode.
      expect(person.options).not.toHaveProperty("settings");
      expect(person.options).not.toHaveProperty("permissionMode");

      const automation = await harness().open(1, {
        scratchpad,
        unattended: {
          allowed_tools: ["Edit(./**)"],
          disallowed_tools: [],
          max_turns: 5,
        },
      });
      expect(automation.options.additionalDirectories).toEqual([scratchpad]);
      expect(automation.options.allowedTools).toEqual(["Edit(./**)", rule]);
    },
  );

  it("leaves the model to Claude Code when an unattended session names none", async () => {
    const h = harness();
    const fake = await h.open(1, {
      unattended: { allowed_tools: [], disallowed_tools: [], max_turns: 5 },
    });
    expect(fake.options).not.toHaveProperty("model");
    expect(fake.options.permissionMode).toBe("dontAsk");
  });

  it("requires the host to name the Claude Code executable", async () => {
    const h = harness();
    await h.send({ cmd: "open", generation: 1, cwd: CWD });
    expect(h.events[0]).toMatchObject({ event: "command_rejected" });
    expect(h.queries).toHaveLength(0);
  });
});

describe("input lifecycle", () => {
  it("reports only what was observed: handed to the SDK, processing, then the result", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    // The SDK has not read its input yet, so there is no evidence to report.
    expect(h.named("input_handed_to_sdk")).toHaveLength(0);

    const written = await fake.readInput();
    await settle();
    expect(written).toMatchObject({
      type: "user",
      message: { role: "user", content: "text of s1" },
      parent_tool_use_id: null,
    });
    expect(written).not.toHaveProperty("priority");
    expect(h.named("input_handed_to_sdk")).toMatchObject([
      { generation: 1, submission_id: "s1" },
    ]);
    expect(h.named("input_processing")).toHaveLength(0);

    const uuid = written.uuid as string;
    fake.push({
      type: "stream_event",
      parent_tool_use_id: null,
      user_message_uuid: uuid,
      user_message_uuids: [uuid],
      event: { type: "message_start", message: { id: "msg_1" } },
    });
    fake.push({
      type: "stream_event",
      parent_tool_use_id: null,
      event: {
        type: "content_block_delta",
        index: 0,
        delta: { type: "text_delta", text: "Hel" },
      },
    });
    fake.push({
      type: "assistant",
      uuid: "a-1",
      parent_tool_use_id: null,
      user_message_uuid: uuid,
      user_message_uuids: [uuid],
      message: {
        id: "msg_1",
        content: [
          { type: "text", text: "Hello" },
          {
            type: "tool_use",
            id: "toolu_1",
            name: "Read",
            input: { file_path: "a" },
          },
        ],
      },
    });
    fake.push({
      type: "user",
      parent_tool_use_id: null,
      message: {
        role: "user",
        content: [
          { type: "tool_result", tool_use_id: "toolu_1", content: "file body" },
        ],
      },
    });
    fake.push(result([uuid]));
    await settle();

    expect(h.named("input_processing")).toMatchObject([
      { submission_ids: ["s1"] },
    ]);
    expect(h.named("delta")).toMatchObject([
      { kind: "text", text: "Hel", index: 0 },
    ]);
    expect(h.named("assistant_content")).toMatchObject([
      {
        message_id: "msg_1",
        blocks: [
          { type: "text", text: "Hello" },
          {
            type: "tool_use",
            id: "toolu_1",
            name: "Read",
            input: { file_path: "a" },
          },
        ],
      },
    ]);
    expect(h.named("tool_result")).toMatchObject([
      {
        tool_use_id: "toolu_1",
        is_error: false,
        text: "file body",
        truncated: false,
      },
    ]);
    expect(h.named("turn_result")).toMatchObject([
      {
        generation: 1,
        correlation: "uuid",
        submission_ids: ["s1"],
        pending_submission_ids: [],
        subtype: "success",
        is_error: false,
        result_text: "done",
        session_id: "native-session",
      },
    ]);
    expect(h.events.map((event) => event.event)).not.toContain("accepted");
  });

  it("hands text, a native image and a file snapshot reference to the SDK as one prompt", async () => {
    const h = harness();
    const fake = await h.open(1, { permission_mode: "plan" });
    const path = join(CWD, "attachment-123.txt");
    await h.send(
      submit("s1", {
        text: "Compare the screenshot and these notes",
        attachments: [
          { type: "image", media_type: "image/png", data: "iVBORw0KGgo=" },
          { type: "file", name: "notes.txt", path },
        ],
      }),
    );
    expect(h.named("command_rejected")).toEqual([]);
    expect(fake.options.permissionMode).toBe("plan");
    expect((await fake.readInput()).message).toEqual({
      role: "user",
      content: [
        { type: "text", text: "Compare the screenshot and these notes" },
        {
          type: "image",
          source: {
            type: "base64",
            media_type: "image/png",
            data: "iVBORw0KGgo=",
          },
        },
        {
          type: "text",
          text: `Read this Chat attachment snapshot: ${JSON.stringify({ name: "notes.txt", path })}`,
        },
      ],
    });
    expect(h.named("input_handed_to_sdk")).toMatchObject([
      { submission_id: "s1" },
    ]);
  });

  it("rejects unsupported image content and accepts the corrected file-only prompt", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(
      submit("s1", {
        text: "",
        attachments: [
          { type: "image", media_type: "image/svg+xml", data: "PHN2Zz4=" },
        ],
      }),
    );
    expect(h.named("command_rejected")).toMatchObject([
      { id: "c2", code: "invalid_command" },
    ]);
    expect(h.named("input_handed_to_sdk")).toEqual([]);

    const path = join(CWD, "attachment-123.txt");
    await h.send(
      submit("s1", {
        text: "",
        attachments: [{ type: "file", name: "notes.txt", path }],
      }),
    );
    expect(h.named("command_rejected")).toHaveLength(1);
    expect((await fake.readInput()).message).toEqual({
      role: "user",
      content: [
        {
          type: "text",
          text: `Read this Chat attachment snapshot: ${JSON.stringify({ name: "notes.txt", path })}`,
        },
      ],
    });
  });

  it("sends supplied context as labelled parts ahead of the person's words", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(
      submit("s1", {
        text: "Is this safe?",
        context: ["Agent defaults", "Quoted passage"],
      }),
    );
    expect((await fake.readInput()).message).toEqual({
      role: "user",
      content: [
        { type: "text", text: "Agent defaults" },
        { type: "text", text: "Quoted passage" },
        { type: "text", text: "Is this safe?" },
      ],
    });
  });

  it("keeps one active turn unless the host explicitly sends into it", async () => {
    const h = harness();
    await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2"));
    expect(h.named("command_rejected")).toMatchObject([
      { code: "turn_active" },
    ]);
    await h.send(submit("s1", { allow_active_turn: true }));
    expect(h.named("command_rejected")[1]).toMatchObject({
      code: "duplicate_submission",
    });
  });

  it("binds one result to every input the turn merged", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { allow_active_turn: true }));
    await h.send(submit("s3", { allow_active_turn: true }));
    const first = await fake.readInput();
    const second = await fake.readInput();
    fake.push(
      result([first.uuid as string, second.uuid as string, "not-ours"], {
        queued_turn_count: 1,
      }),
    );
    await settle();
    expect(h.named("turn_result")).toMatchObject([
      {
        correlation: "uuid",
        submission_ids: ["s1", "s2"],
        unmatched_uuids: ["not-ours"],
        pending_submission_ids: ["s3"],
        queued_turn_count: 1,
      },
    ]);
    // s3 is still unresolved, so the turn is still active for the host.
    await h.send(submit("s4"));
    expect(h.named("command_rejected")).toMatchObject([
      { code: "turn_active" },
    ]);
  });

  it("does not guess which input an uncorrelated result answers", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await fake.readInput();
    fake.push(
      result(undefined, {
        subtype: "error_during_execution",
        is_error: true,
        errors: ["boom"],
        result: undefined,
      }),
    );
    await settle();
    expect(h.named("turn_result")).toMatchObject([
      {
        correlation: "none",
        submission_ids: [],
        pending_submission_ids: ["s1"],
        subtype: "error_during_execution",
        is_error: true,
        errors: ["boom"],
      },
    ]);
  });

  it("names the command or path of each tool Claude Code denied", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    const written = await fake.readInput();
    fake.push(
      result([written.uuid as string], {
        permission_denials: [
          {
            tool_name: "PowerShell",
            tool_use_id: "toolu_1",
            tool_input: { command: "node test.js" },
          },
          {
            tool_name: "Write",
            tool_use_id: "toolu_2",
            tool_input: { file_path: "a.txt" },
          },
          {
            tool_name: "Grep",
            tool_use_id: "toolu_3",
            tool_input: { pattern: "x", path: "C:\\outside" },
          },
          {
            tool_name: "NotebookEdit",
            tool_use_id: "toolu_4",
            tool_input: { notebook_path: "n.ipynb" },
          },
          { tool_name: "WebSearch", tool_use_id: "toolu_5", tool_input: {} },
        ],
      }),
    );
    await settle();
    // #387 3B1: a file tool refused outside the step's folder names the path.
    expect(h.named("turn_result")).toEqual([
      expect.objectContaining({
        denials: [
          { tool_name: "PowerShell", command: "node test.js", path: null },
          { tool_name: "Write", command: null, path: "a.txt" },
          { tool_name: "Grep", command: null, path: "C:\\outside" },
          { tool_name: "NotebookEdit", command: null, path: "n.ipynb" },
          { tool_name: "WebSearch", command: null, path: null },
        ],
      }),
    ]);
  });
});

describe("permissions and questions", () => {
  it("keeps reading output while a permission answer is pending, then returns the answer", async () => {
    const h = harness();
    const fake = await h.open();
    const ask = fake.askPermission(
      "Bash",
      { command: "ls" },
      {
        title: "Claude wants to run ls",
        suggestions: [
          { type: "setMode", mode: "acceptEdits", destination: "session" },
        ],
      },
    );
    await settle();
    const [request] = h.named("permission_request");
    expect(request).toMatchObject({
      generation: 1,
      tool_name: "Bash",
      tool_use_id: "toolu_1",
      input: { command: "ls" },
      title: "Claude wants to run ls",
      can_remember: true,
    });

    fake.push({
      type: "stream_event",
      parent_tool_use_id: null,
      event: {
        type: "content_block_delta",
        index: 1,
        delta: { type: "thinking_delta", thinking: "hm" },
      },
    });
    await settle();
    expect(h.named("delta")).toMatchObject([{ kind: "thinking", text: "hm" }]);
    expect(ask.settled()).toBeUndefined();

    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: request?.request_id,
      decision: { kind: "allow", remember: true },
    });
    expect(await ask.result).toEqual({
      behavior: "allow",
      updatedInput: { command: "ls" },
      updatedPermissions: [
        { type: "setMode", mode: "acceptEdits", destination: "session" },
      ],
    });
    expect(h.named("request_resolved")).toMatchObject([
      { request_id: request?.request_id, outcome: "allow" },
    ]);
  });

  it("never turns on full access by remembering an answer", async () => {
    const h = harness();
    const fake = await h.open();
    const rule: PermissionUpdate = {
      type: "addRules",
      rules: [{ toolName: "Bash", ruleContent: "npm test" }],
      behavior: "allow",
      destination: "session",
    };
    const ask = fake.askPermission(
      "ExitPlanMode",
      { plan: "Ship it" },
      {
        suggestions: [
          {
            type: "setMode",
            mode: "bypassPermissions",
            destination: "session",
          },
          rule,
        ],
      },
    );
    await settle();
    const [request] = h.named("permission_request");
    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: request?.request_id,
      decision: { kind: "allow", remember: true },
    });
    expect(await ask.result).toEqual({
      behavior: "allow",
      updatedInput: { plan: "Ship it" },
      updatedPermissions: [rule],
    });

    // With nothing else to remember, remembering is not offered.
    fake.askPermission(
      "ExitPlanMode",
      { plan: "Again" },
      {
        suggestions: [
          {
            type: "setMode",
            mode: "bypassPermissions",
            destination: "session",
          },
        ],
      },
    );
    await settle();
    expect(h.named("permission_request").at(-1)?.can_remember).toBe(false);
  });

  it("returns a denial with the user's message", async () => {
    const h = harness();
    const fake = await h.open();
    const ask = fake.askPermission("Write", { file_path: "a" });
    await settle();
    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: h.named("permission_request")[0]?.request_id,
      decision: { kind: "deny", message: "not that file" },
    });
    expect(await ask.result).toEqual({
      behavior: "deny",
      message: "not that file",
    });
  });

  it("names the sub-agent that asks a native question", async () => {
    const h = harness();
    const fake = await h.open();
    fake.askPermission(
      "AskUserQuestion",
      { questions: [{ question: "Which format?", options: [] }] },
      { agentID: "task_1" },
    );
    await settle();
    expect(h.named("question_request")).toMatchObject([{ agent_id: "task_1" }]);
  });

  it("carries a native question to the host and the answers back", async () => {
    const h = harness();
    const fake = await h.open();
    const questions = [
      {
        question: "Which format?",
        header: "Format",
        options: [
          { label: "Summary", description: "Brief" },
          { label: "Detailed", description: "Full" },
        ],
        multiSelect: false,
      },
      {
        question: "Which sections?",
        header: "Sections",
        options: [
          { label: "Intro", description: "First" },
          { label: "Summary", description: "Last" },
        ],
        multiSelect: true,
      },
    ];
    const ask = fake.askPermission("AskUserQuestion", { questions });
    await settle();
    expect(h.named("permission_request")).toHaveLength(0);
    const [request] = h.named("question_request");
    expect(request).toMatchObject({
      generation: 1,
      questions,
      agent_id: null,
    });

    // A question cannot be answered as if it were a tool approval.
    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: request?.request_id,
      decision: { kind: "allow" },
    });
    expect(h.named("command_rejected")).toMatchObject([
      { code: "invalid_command" },
    ]);

    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: request?.request_id,
      decision: {
        kind: "answer",
        answers: {
          "Which format?": "Summary",
          "Which sections?": ["Intro", "Summary"],
        },
      },
    });
    expect(await ask.result).toEqual({
      behavior: "allow",
      updatedInput: {
        questions,
        answers: {
          "Which format?": "Summary",
          "Which sections?": "Intro, Summary",
        },
      },
    });
  });

  it("invalidates an answer once the SDK cancels the request", async () => {
    const h = harness();
    const fake = await h.open();
    const ask = fake.askPermission("Bash", { command: "ls" });
    await settle();
    const requestId = h.named("permission_request")[0]?.request_id;
    ask.abort.abort();
    await settle();
    expect(h.named("request_cancelled")).toMatchObject([
      { request_id: requestId, reason: "aborted" },
    ]);
    expect(await ask.result).toMatchObject({ behavior: "deny" });

    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: requestId,
      decision: { kind: "allow" },
    });
    expect(h.named("command_rejected")).toMatchObject([
      { code: "stale_request" },
    ]);
    expect(h.named("request_resolved")).toHaveLength(0);
  });

  it("lets Stop win a race with a late approval", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    const written = await fake.readInput();
    const ask = fake.askPermission("Bash", { command: "rm -rf build" });
    await settle();
    const requestId = h.named("permission_request")[0]?.request_id;
    fake.interruptReply = {
      still_queued: [written.uuid as string, "cron-uuid"],
    };

    // Both lines arrive before the bridge yields: interrupt first, approval second.
    h.bridge.handleLine(
      JSON.stringify({ id: "stop", cmd: "interrupt", generation: 1 }),
    );
    h.bridge.handleLine(
      JSON.stringify({
        id: "late",
        cmd: "respond",
        generation: 1,
        request_id: requestId,
        decision: { kind: "allow" },
      }),
    );
    await settle();

    expect(fake.interrupts).toBe(1);
    expect(await ask.result).toMatchObject({
      behavior: "deny",
      interrupt: true,
    });
    expect(h.named("request_cancelled")).toMatchObject([
      { request_id: requestId, reason: "interrupted" },
    ]);
    expect(h.named("command_rejected")).toMatchObject([
      { id: "late", code: "stale_request" },
    ]);
    // The receipt acknowledges the interrupt; it is not the turn's terminal result.
    expect(h.named("interrupt_result")).toMatchObject([
      { id: "stop", receipt: true, still_queued_submission_ids: ["s1"] },
    ]);
    expect(h.named("turn_result")).toHaveLength(0);
  });

  it("reports an interrupt the SDK failed to deliver as a thrown failure", async () => {
    const h = harness();
    const fake = await h.open();
    fake.interruptReply = new Error("transport closed");
    await h.send({ cmd: "interrupt", generation: 1 });
    expect(h.named("sdk_error")).toMatchObject([
      {
        generation: 1,
        source: "interrupt",
        error: { message: "transport closed" },
      },
    ]);
  });
});

/** Talks to the tool the session was given, as Claude Code does: over MCP. */
async function connect(options: Options, name = "ticketd_design") {
  const server = options.mcpServers?.[name];
  if (server?.type !== "sdk") throw new Error(`no ${name} tool`);
  const replies = new Map<number, (result: unknown) => void>();
  const transport: Parameters<typeof server.instance.connect>[0] = {
    start: async () => {},
    close: async () => {},
    send: async (message) => {
      if ("id" in message && "result" in message) {
        replies.get(Number(message.id))?.(message.result);
      }
    },
  };
  // A server takes one connection for as long as it lives.
  await server.instance.connect(transport);
  let id = 0;
  const ask = (method: string, params: object) =>
    new Promise<unknown>((resolve) => {
      replies.set(++id, resolve);
      transport.onmessage?.({
        jsonrpc: "2.0",
        id,
        method,
        params: { ...params },
      });
    });
  return {
    tools: async () =>
      (await ask("tools/list", {})) as {
        tools: Array<{ name: string; _meta?: Record<string, unknown> }>;
      },
    call: async (input: Record<string, unknown>) => {
      const result = (await ask("tools/call", {
        name,
        arguments: input,
      })) as { isError?: boolean; content: Array<{ text: string }> };
      return { ...result, text: result.content[0]?.text ?? "" };
    },
  };
}

describe("the Design tool", () => {
  const design = {
    cli: process.execPath,
    verbs: ["open", "save", "reply"],
    refused_options: ["--workspace", "--target"],
    description: "Run one of ticketd's Design commands.",
  };
  const NAME = "mcp__ticketd_design__ticketd_design";

  /** A folder where `node design …` runs a stand-in for `ticketd design …`. */
  function standIn() {
    const folder = mkdtempSync(join(tmpdir(), "ticketd-design-tool-"));
    writeFileSync(
      join(folder, "design"),
      `let input = "";
process.stdin.on("data", (chunk) => (input += chunk));
process.stdin.on("end", () => {
  const words = process.argv.slice(2);
  process.stdout.write(JSON.stringify({ words, input }));
  if (words[0] === "save") {
    process.stderr.write("no message of this turn was sent from this Design.");
    process.exitCode = 1;
  }
});
`,
    );
    return folder;
  }

  it("runs the named program with the Design command's words, without a shell", async () => {
    const folder = standIn();
    try {
      const fake = await harness().open(1, {
        cwd: folder,
        design_tool: design,
      });
      const tool = await connect(fake.options);
      const opened = await tool.call({
        arguments: ["open", "a b; echo $HOME"],
        stdin: "from the Agent",
      });
      expect(opened.isError).toBeUndefined();
      expect(JSON.parse(opened.text)).toEqual({
        words: ["open", "a b; echo $HOME"],
        input: "from the Agent",
      });
      // Claude Code keeps it loaded instead of waiting for a search.
      expect((await tool.tools()).tools).toMatchObject([
        { name: "ticketd_design", _meta: { "anthropic/alwaysLoad": true } },
      ]);

      // What the command says when it refuses reaches the Agent word for word.
      const refused = await tool.call({ arguments: ["save", "a"] });
      expect(refused.isError).toBe(true);
      expect(refused.text).toContain(
        "no message of this turn was sent from this Design.",
      );
    } finally {
      rmSync(folder, { recursive: true, force: true });
    }
  });

  it("runs nothing but the Design commands", async () => {
    const fake = await harness().open(1, { design_tool: design });
    const tool = await connect(fake.options);
    for (const words of [
      ["show", "T-1"],
      ["design", "open", "a"],
      ["open", "a", "--workspace=/elsewhere"],
    ]) {
      const refused = await tool.call({ arguments: words });
      expect(refused.isError).toBe(true);
      expect(refused.text).toContain("ticketd_design tool:");
    }
  });

  it("passes on no option the host refuses", async () => {
    const fake = await harness().open(1, {
      design_tool: { ...design, refused_options: ["--elsewhere"] },
    });
    const tool = await connect(fake.options);
    const refused = await tool.call({
      arguments: ["open", "a", "--elsewhere=/there"],
    });
    expect(refused.isError).toBe(true);
    expect(refused.text).toContain("ticketd_design tool:");
  });

  it("asks nothing for its own tool and asks as before for everything else", async () => {
    const h = harness();
    const fake = await h.open(1, { design_tool: design });
    const own = fake.askPermission(
      NAME,
      { arguments: ["save", "a"] },
      { mcpServer: { name: "ticketd_design", source: "sdk" } },
    );
    expect(await own.result).toEqual({
      behavior: "allow",
      updatedInput: { arguments: ["save", "a"] },
    });
    expect(h.named("permission_request")).toHaveLength(0);

    // A person's own server of the same name, a Claude Code that does not say where
    // a server is from, and every other tool.
    fake.askPermission(
      NAME,
      {},
      { mcpServer: { name: "ticketd_design", source: "user" } },
    );
    fake.askPermission(NAME, {});
    fake.askPermission("Bash", { command: "ticketd design save a" });
    await settle();
    expect(h.named("permission_request")).toHaveLength(3);
  });

  it("is given to no session the host did not name it for", async () => {
    const plain = await harness().open(1);
    expect(plain.options).not.toHaveProperty("mcpServers");

    const unattended = await harness().open(1, {
      design_tool: design,
      unattended: { allowed_tools: [], disallowed_tools: [], max_turns: 1 },
    });
    expect(unattended.options.mcpServers).toEqual({});
  });
});

describe("the draft tool", () => {
  const draft = {
    cli: process.execPath,
    verbs: ["show", "save"],
    refused_options: ["--id"],
    description: "Read and save this Chat's template draft.",
  };
  const unattended = {
    allowed_tools: ["Bash(ticketd *)"],
    disallowed_tools: ["Read"],
    max_turns: 1,
  };

  it("is the only thing the Chat that builds a template has beside its commands", async () => {
    const fake = await harness().open(1, { draft_tool: draft, unattended });
    expect(Object.keys(fake.options.mcpServers ?? {})).toEqual([
      "ticketd_draft",
    ]);
    expect(fake.options.allowedTools).toEqual([
      "Bash(ticketd *)",
      "mcp__ticketd_draft__ticketd_draft",
    ]);
    expect(fake.options.permissionMode).toBe("dontAsk");
  });

  it("saves a whole file with quotes and line breaks as it was given", async () => {
    const folder = mkdtempSync(join(tmpdir(), "ticketd-draft-tool-"));
    try {
      writeFileSync(
        join(folder, "template"),
        `let input = "";
process.stdin.on("data", (chunk) => (input += chunk));
process.stdin.on("end", () =>
  process.stdout.write(JSON.stringify({ words: process.argv.slice(2), input })));
`,
      );
      const fake = await harness().open(1, {
        cwd: folder,
        draft_tool: draft,
        unattended,
      });
      const tool = await connect(fake.options, "ticketd_draft");
      const file = JSON.stringify({ text: 'It\'s `$HOME`\n{"a"}' }, null, 2);
      const saved = await tool.call({
        arguments: ["save", "--file", "-", "--revision", "3"],
        stdin: file,
      });
      expect(JSON.parse(saved.text)).toEqual({
        words: ["draft", "save", "--file", "-", "--revision", "3"],
        input: file,
      });

      for (const words of [["delete"], ["save", "--id=another"]]) {
        const refused = await tool.call({ arguments: words });
        expect(refused.isError).toBe(true);
        expect(refused.text).toContain("ticketd_draft tool:");
      }
    } finally {
      rmSync(folder, { recursive: true, force: true });
    }
  });
});

describe("stop_task", () => {
  it("asks the SDK to stop one task and says it asked, leaving the session and its requests alone", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await fake.readInput();
    const ask = fake.askPermission("Bash", { command: "ls" });
    await settle();

    await h.send({
      id: "one",
      cmd: "stop_task",
      generation: 1,
      task_id: "task_a",
    });

    expect(fake.stopped).toEqual(["task_a"]);
    expect(fake.interrupts).toBe(0);
    expect(h.named("stop_task_result")).toMatchObject([
      {
        id: "one",
        generation: 1,
        task_id: "task_a",
        outcome: "asked",
        message: null,
      },
    ]);
    // The turn and its request are untouched: only the task was asked to stop.
    expect(h.named("request_cancelled")).toHaveLength(0);
    expect(ask.settled()).toBeUndefined();
  });

  it("reports a stop the SDK failed as refused, with its words", async () => {
    const h = harness();
    const fake = await h.open();
    fake.stopTaskError = new Error("no such task");
    await h.send({
      id: "one",
      cmd: "stop_task",
      generation: 1,
      task_id: "task_a",
    });
    expect(h.named("stop_task_result")).toMatchObject([
      {
        id: "one",
        task_id: "task_a",
        outcome: "refused",
        message: "no such task",
      },
    ]);
  });

  it("says so when this SDK cannot stop a task", async () => {
    const h = harness();
    const fake = await h.open();
    // An SDK older than the one the bridge is built against has no `stopTask`.
    delete (fake as { stopTask?: unknown }).stopTask;
    await h.send({
      id: "one",
      cmd: "stop_task",
      generation: 1,
      task_id: "task_a",
    });
    expect(h.named("stop_task_result")).toMatchObject([
      { id: "one", outcome: "refused" },
    ]);
  });

  it("is strict: no task, an empty task and unknown keys are rejected, and so is another generation", async () => {
    const h = harness();
    await h.open();
    await h.send({ id: "a", cmd: "stop_task", generation: 1 });
    await h.send({ id: "b", cmd: "stop_task", generation: 1, task_id: "" });
    await h.send({
      id: "c",
      cmd: "stop_task",
      generation: 1,
      task_id: "t",
      all: true,
    });
    await h.send({ id: "d", cmd: "stop_task", generation: 2, task_id: "t" });
    expect(h.named("command_rejected")).toMatchObject([
      { id: "a", code: "invalid_command" },
      { id: "b", code: "invalid_command" },
      { id: "c", code: "invalid_command" },
      { id: "d", code: "stale_generation" },
    ]);
    expect(h.named("stop_task_result")).toHaveLength(0);
  });
});

describe("generations", () => {
  it("rejects commands and answers addressed to another generation", async () => {
    const h = harness();
    const first = await h.open(1);
    const ask = first.askPermission("Bash", { command: "ls" });
    await settle();
    const staleRequest = h.named("permission_request")[0]?.request_id;

    await h.send({
      cmd: "open",
      generation: 2,
      cwd: CWD,
      claude_executable: CLAUDE,
    });
    expect(h.named("command_rejected")).toMatchObject([
      { code: "session_exists" },
    ]);

    await h.send({ cmd: "close", generation: 1 });
    expect(first.closed).toBe(true);
    expect(await ask.result).toMatchObject({ behavior: "deny" });
    expect(h.named("session_ended")).toMatchObject([
      { generation: 1, reason: "closed" },
    ]);

    await h.send({
      cmd: "open",
      generation: 1,
      cwd: CWD,
      claude_executable: CLAUDE,
    });
    expect(h.named("command_rejected")[1]).toMatchObject({
      code: "stale_generation",
    });

    await h.open(2);
    await h.send({
      cmd: "respond",
      generation: 1,
      request_id: staleRequest,
      decision: { kind: "allow" },
    });
    await h.send({
      cmd: "respond",
      generation: 2,
      request_id: staleRequest,
      decision: { kind: "allow" },
    });
    await h.send(submit("s1"));
    expect(h.named("command_rejected").slice(2)).toMatchObject([
      { code: "stale_generation" },
      { code: "stale_request" },
      { code: "stale_generation" },
    ]);
    expect(h.named("session_ended")).toHaveLength(1);
  });
});

describe("process loss and unknown frames", () => {
  it("reports each unfinished input with the last evidence seen when Claude Code is lost", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { allow_active_turn: true }));
    await h.send(submit("s3", { allow_active_turn: true }));
    const first = await fake.readInput();
    await fake.readInput();
    fake.push({
      type: "assistant",
      uuid: "a-1",
      parent_tool_use_id: null,
      user_message_uuid: first.uuid,
      message: { id: "msg_1", content: [] },
    });
    const ask = fake.askPermission("Bash", { command: "ls" });
    await settle();

    fake.crash(new Error("Claude Code process exited with code 1"));
    await settle();

    expect(h.named("session_ended")).toMatchObject([
      {
        generation: 1,
        reason: "sdk_error",
        error: {
          name: "Error",
          message: "Claude Code process exited with code 1",
        },
        unresolved_inputs: [
          { submission_id: "s1", evidence: "processing" },
          { submission_id: "s2", evidence: "handed_to_sdk" },
          { submission_id: "s3", evidence: "none" },
        ],
      },
    ]);
    expect(h.named("request_cancelled")).toMatchObject([
      { reason: "session_ended" },
    ]);
    expect(await ask.result).toMatchObject({ behavior: "deny" });
    expect(fake.closed).toBe(true);

    // The lost generation is gone; a later one was never opened.
    await h.send(submit("s4"));
    await h.send({ cmd: "interrupt", generation: 2 });
    expect(h.named("command_rejected")).toMatchObject([
      { code: "stale_generation" },
      { code: "no_session" },
    ]);
  });

  it("reports the output stream ending without a close as a loss, not a clean close", async () => {
    const h = harness();
    const fake = await h.open();
    fake.close();
    await settle();
    expect(h.named("session_ended")).toMatchObject([
      { reason: "output_ended", error: null, unresolved_inputs: [] },
    ]);
  });

  it("forwards frames it does not map as a bounded fallback and keeps going", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push({ type: "from_the_future", payload: "x".repeat(50_000) });
    fake.push("not even an object");
    fake.push({ type: "system", subtype: "status", status: "compacting" });
    fake.push({
      type: "system",
      subtype: "init",
      session_id: "native-session",
      claude_code_version: "2.1.322",
      cwd: CWD,
      model: "claude-test",
      permissionMode: "default",
      capabilities: ["interrupt_receipt_v1"],
    });
    await settle();
    const unmapped = h.named("sdk_message_unmapped");
    expect(unmapped).toMatchObject([
      { sdk_type: "from_the_future", sdk_subtype: null, truncated: true },
      { sdk_type: null, truncated: false, json: '"not even an object"' },
      { sdk_type: "system", sdk_subtype: "status", truncated: false },
    ]);
    expect(unmapped[0]?.json.length).toBe(4096);
    expect(h.named("session_info")).toMatchObject([
      {
        session_id: "native-session",
        claude_code_version: "2.1.322",
        permission_mode: "default",
        capabilities: ["interrupt_receipt_v1"],
      },
    ]);
    expect(h.named("session_ended")).toHaveLength(0);
  });

  it("forwards only typed inline pictures from a live tool result", async () => {
    const h = harness();
    const fake = await h.open();
    const source = {
      type: "base64",
      media_type: "image/png",
      data: "aGVsbG8=",
    };
    for (const replay of [false, true]) {
      fake.push({
        type: "user",
        session_id: "native-session",
        isReplay: replay,
        message: {
          role: "user",
          content: [
            {
              type: "tool_result",
              tool_use_id: "toolu_picture",
              content: [
                { type: "image", source, text: "private image property" },
                { type: "text", text: "Screenshot captured" },
                {
                  type: "image",
                  source: { type: "url", url: "file:///private.png" },
                },
              ],
            },
          ],
        },
      });
    }
    fake.push({
      type: "an_unknown_result",
      result: { content: [{ type: "image", source }] },
    });
    await settle();
    expect(h.named("tool_result")).toMatchObject([
      {
        tool_use_id: "toolu_picture",
        text: "[image]\nScreenshot captured\n[image]",
        picture_session: "native-session",
        pictures: [{ media_type: "image/png", data: "aGVsbG8=" }, null],
      },
      { text: "[image]\nScreenshot captured\n[image]" },
    ]);
    expect(h.named("tool_result")[1]).not.toHaveProperty("pictures");
    expect(h.named("sdk_message_unmapped")[0]?.json).toContain("[image]");
    expect(h.named("sdk_message_unmapped")[0]?.json).not.toContain(source.data);
  });

  it("marks a tool result it had to shorten", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push({
      type: "user",
      parent_tool_use_id: null,
      message: {
        role: "user",
        content: [
          {
            type: "tool_result",
            tool_use_id: "toolu_9",
            is_error: true,
            content: [
              { type: "text", text: `head${"y".repeat(1_048_576)}tail` },
            ],
          },
        ],
      },
    });
    await settle();
    const [toolResult] = h.named("tool_result");
    expect(toolResult).toMatchObject({
      tool_use_id: "toolu_9",
      is_error: true,
      truncated: true,
    });
    // The end is kept, as the host and the transcript say.
    expect(toolResult?.text.length).toBe(1_048_576);
    expect(toolResult?.text.startsWith("yyyy")).toBe(true);
    expect(toolResult?.text.endsWith("ytail")).toBe(true);
  });

  it("rejects lines that are not commands without stopping", async () => {
    const h = harness();
    h.bridge.handleLine("{nope");
    await h.send({ cmd: "dance" });
    await h.send({ cmd: "hello", protocol: 1 });
    expect(h.events.map((event) => event.event)).toEqual([
      "command_rejected",
      "command_rejected",
      "hello",
    ]);
    expect(h.events[0]).toMatchObject({ id: null, code: "invalid_json" });
    expect(h.events[1]).toMatchObject({ id: "c1", code: "invalid_command" });
  });
});

describe("reasoning, files, context and settings", () => {
  it("says when a thinking block starts and stops, redacted ones included", async () => {
    const h = harness();
    const fake = await h.open();
    const stream = (event: object) =>
      fake.push({ type: "stream_event", parent_tool_use_id: null, event });
    stream({
      type: "content_block_start",
      index: 0,
      content_block: { type: "thinking", thinking: "" },
    });
    stream({ type: "content_block_stop", index: 0 });
    stream({
      type: "content_block_start",
      index: 1,
      content_block: { type: "redacted_thinking", data: "x" },
    });
    // A text block's stop is framing, not thinking.
    stream({
      type: "content_block_start",
      index: 2,
      content_block: { type: "text", text: "" },
    });
    stream({ type: "content_block_stop", index: 2 });
    await settle();
    expect(
      h.named("thinking").map(({ phase, index, redacted }) => ({
        phase,
        index,
        redacted,
      })),
    ).toEqual([
      { phase: "started", index: 0, redacted: false },
      { phase: "stopped", index: 0, redacted: false },
      { phase: "started", index: 1, redacted: true },
    ]);
  });

  it("forwards what an edit's structured result reports, and nothing for other tools", async () => {
    const h = harness();
    const fake = await h.open();
    const toolResult = (tool_use_result: unknown) =>
      fake.push({
        type: "user",
        parent_tool_use_id: null,
        tool_use_result,
        message: {
          role: "user",
          content: [{ type: "tool_result", tool_use_id: "t", content: "ok" }],
        },
      });
    toolResult({
      filePath: "/work/a.ts",
      oldString: "a",
      newString: "b",
      structuredPatch: [
        {
          oldStart: 1,
          oldLines: 2,
          newStart: 1,
          newLines: 3,
          lines: ["-a", "+b", "+c", " d"],
        },
      ],
    });
    toolResult({
      type: "create",
      filePath: "/work/new.ts",
      content: "one\ntwo\n",
      structuredPatch: [],
      originalFile: null,
    });
    toolResult({ task: { id: "1", subject: "Write tests" } });
    toolResult({ file: { filePath: "/work/read.ts", content: "x" } });
    await settle();
    expect(h.named("tool_result").map((event) => event.outcome)).toEqual([
      {
        kind: "file",
        path: "/work/a.ts",
        change: null,
        added_lines: 2,
        removed_lines: 1,
        patch: "@@ -1,2 +1,3 @@\n-a\n+b\n+c\n d\n",
      },
      {
        kind: "file",
        path: "/work/new.ts",
        change: "create",
        added_lines: 2,
        removed_lines: 0,
        patch: "@@ -0,0 +1,2 @@\n+one\n+two\n",
      },
      { kind: "task_created", task_id: "1", subject: "Write tests" },
      null,
    ]);
  });

  it("reports the slash commands Claude Code lists at start", async () => {
    initCommands = [
      {
        name: "review",
        description: "Review a pull request",
        argumentHint: "",
      },
      { name: "", description: "nameless" },
      { name: "compact", description: "" },
    ];
    const h = harness();
    await h.open();
    initCommands = [];
    expect(h.named("session_initialized")[0]?.commands).toEqual([
      { name: "review", description: "Review a pull request" },
      { name: "compact", description: null },
    ]);
  });

  it("reports the models at start and the context Claude Code counts after a turn", async () => {
    initModels = [
      {
        value: "default",
        resolvedModel: "claude-opus-test",
        displayName: "Default",
        description: "Recommended",
        supportedEffortLevels: ["low", "high"],
      },
      {
        value: "haiku",
        displayName: "Haiku",
        description: "",
        supportsEffort: false,
      },
    ];
    const h = harness();
    const fake = await h.open();
    initModels = [];
    expect(h.named("session_initialized")[0]?.models).toEqual([
      {
        value: "default",
        resolved_model: "claude-opus-test",
        display_name: "Default",
        description: "Recommended",
        effort_levels: ["low", "high"],
      },
      {
        value: "haiku",
        resolved_model: null,
        display_name: "Haiku",
        description: "",
        effort_levels: [],
      },
    ]);
    fake.contextUsage = {
      totalTokens: 124_000,
      maxTokens: 200_000,
      isAutoCompactEnabled: true,
      autoCompactThreshold: 167_000,
      categories: [
        { name: "Messages", tokens: 100_000, kind: "used", color: "" },
        { name: "Free space", tokens: 76_000, kind: "free", color: "" },
        { name: "Empty", tokens: 0, kind: "used", color: "" },
      ],
    };
    fake.push(result(undefined));
    fake.push({
      type: "system",
      subtype: "compact_boundary",
      compact_metadata: { trigger: "auto", pre_tokens: 1 },
    });
    await settle();
    expect(h.named("context_usage")[0]).toMatchObject({
      total_tokens: 124_000,
      max_tokens: 200_000,
      categories: [{ name: "Messages", tokens: 100_000 }],
      compacts_at: 167_000,
    });
    expect(h.named("compacted")).toHaveLength(1);
  });

  it("changes a setting through the SDK, full access included", async () => {
    const h = harness();
    const fake = await h.open();
    const set = (setting: object) =>
      h.send({ cmd: "set_setting", generation: 1, setting });
    await set({ kind: "model", value: "opus" });
    await set({ kind: "effort", value: "high" });
    await set({ kind: "permission", value: "acceptEdits" });
    await set({ kind: "permission", value: "bypassPermissions" });
    await set({ kind: "permission", value: "dontAsk" });
    fake.settingError = new Error("unknown model");
    await set({ kind: "model", value: "nope" });
    expect(fake.settingsApplied).toEqual([
      { model: "opus" },
      { effortLevel: "high" },
      { mode: "acceptEdits" },
      { mode: "bypassPermissions" },
    ]);
    expect(
      h.events
        .filter(
          (event) =>
            event.event === "setting_result" ||
            event.event === "command_rejected",
        )
        .map((event) => ("outcome" in event ? event.outcome : event.event)),
    ).toEqual([
      "applied",
      "applied",
      "applied",
      "applied",
      "command_rejected",
      "refused",
    ]);
    expect(h.named("setting_result").at(-1)?.message).toBe("unknown model");
  });
});

describe("sub-agents", () => {
  const started = (extra: Record<string, unknown> = {}) => ({
    type: "system",
    subtype: "task_started",
    task_id: "agent-1",
    run_id: "run-a",
    tool_use_id: "toolu_agent",
    description: "Find limiter bypasses",
    subagent_type: "Explore",
    task_type: "local_agent",
    is_backgrounded: false,
    spawn_depth: 1,
    prompt: "Find every way a request could get past the rate limiter.",
    ...extra,
  });

  it("forwards an agent task as typed events from its start to its end", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started());
    fake.push({
      type: "system",
      subtype: "task_updated",
      task_id: "agent-1",
      run_id: "run-a",
      patch: { is_backgrounded: true, status: "running" },
    });
    fake.push({
      type: "system",
      subtype: "task_notification",
      task_id: "agent-1",
      run_id: "run-a",
      tool_use_id: "toolu_agent",
      status: "completed",
      output_file: "/ignored",
      summary: 'Agent "Find limiter bypasses" finished',
    });
    await settle();
    expect(h.named("sdk_message_unmapped")).toHaveLength(0);
    expect(h.named("sub_agent_started")).toMatchObject([
      {
        generation: 1,
        task_id: "agent-1",
        run_id: "run-a",
        tool_use_id: "toolu_agent",
        parent_task_id: null,
        description: "Find limiter bypasses",
        subagent_type: "Explore",
        background: false,
        prompt: "Find every way a request could get past the rate limiter.",
        prompt_truncated: false,
        spawn_depth: 1,
      },
    ]);
    expect(h.named("sub_agent_updated")).toMatchObject([
      {
        task_id: "agent-1",
        run_id: "run-a",
        status: "running",
        background: true,
        description: null,
        error: null,
      },
    ]);
    expect(h.named("sub_agent_ended")).toMatchObject([
      {
        task_id: "agent-1",
        run_id: "run-a",
        tool_use_id: "toolu_agent",
        status: "completed",
        reason: null,
        summary: 'Agent "Find limiter bypasses" finished',
      },
    ]);
  });

  it("only forwards reported token totals for registered sub-agent tasks", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started());
    const progress = {
      type: "system",
      subtype: "task_progress",
      task_id: "agent-1",
      run_id: "run-a",
      usage: { total_tokens: 250, tool_uses: 2, duration_ms: 500 },
    };
    fake.push({ ...progress, task_id: "shell-1" });
    fake.push(progress);
    fake.push({
      ...progress,
      subtype: "task_notification",
      status: "completed",
      usage: { total_tokens: 420, tool_uses: 3, duration_ms: 1000 },
    });
    await settle();
    expect(h.named("sub_agent_updated")).toMatchObject([
      { task_id: "agent-1", run_id: "run-a", usage: { total_tokens: 250 } },
    ]);
    expect(h.named("sub_agent_ended")).toMatchObject([
      { task_id: "agent-1", run_id: "run-a", usage: { total_tokens: 420 } },
    ]);
  });

  it("names the sub-agent that started a nested one", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started({ task_id: "agent-2", parent_task_id: "agent-1" }));
    await settle();
    expect(h.named("sub_agent_started")).toMatchObject([
      { task_id: "agent-2", parent_task_id: "agent-1" },
    ]);
  });

  it("keeps ambient and transcript-less tasks, and their later frames, out", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started({ task_id: "ambient-1", ambient: true }));
    fake.push(started({ task_id: "quiet-1", skip_transcript: true }));
    fake.push({
      type: "system",
      subtype: "task_updated",
      task_id: "ambient-1",
      patch: { status: "completed" },
    });
    fake.push({
      type: "system",
      subtype: "task_notification",
      task_id: "quiet-1",
      status: "completed",
      output_file: "/x",
      summary: "done",
    });
    await settle();
    expect(h.named("sub_agent_started")).toHaveLength(0);
    expect(h.named("background_task_started")).toHaveLength(0);
    expect(h.named("background_task_updated")).toHaveLength(0);
    expect(h.named("background_task_ended")).toHaveLength(0);
    expect(h.named("sdk_message_unmapped")).toHaveLength(4);
  });

  it("takes a task with no type for a sub-agent only when it carries a prompt", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started({ task_id: "plain-1", task_type: undefined }));
    fake.push(
      started({
        task_id: "bare-1",
        task_type: undefined,
        subagent_type: undefined,
        prompt: undefined,
      }),
    );
    await settle();
    expect(h.named("sub_agent_started")).toMatchObject([
      { task_id: "plain-1" },
    ]);
    // The bare one is no agent: it is a background task of no known kind.
    expect(h.named("background_task_started")).toMatchObject([
      { task_id: "bare-1", kind: "other", task_type: null },
    ]);
    expect(h.named("sdk_message_unmapped")).toHaveLength(0);
  });

  it("forwards the whole prompt up to a bound, and says when it cut it", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started({ prompt: "p".repeat(70_000) }));
    await settle();
    const [event] = h.named("sub_agent_started");
    expect(event?.prompt?.length).toBe(65_536);
    expect(event?.prompt_truncated).toBe(true);
  });

  it("reports a resumed run under the same task with its own run id", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(started());
    fake.push(started({ run_id: "run-b", is_backgrounded: true }));
    fake.push({
      type: "system",
      subtype: "task_notification",
      task_id: "agent-1",
      run_id: "run-b",
      status: "stopped",
      reason: "worker_restart",
      output_file: "/x",
      summary: "stopped",
    });
    await settle();
    expect(h.named("sub_agent_started")).toMatchObject([
      { run_id: "run-a", background: false },
      { run_id: "run-b", background: true },
    ]);
    expect(h.named("sub_agent_ended")).toMatchObject([
      { run_id: "run-b", status: "stopped", reason: "worker_restart" },
    ]);
  });

  it("keeps the tag and the model on a sub-agent's frames", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push({
      type: "assistant",
      uuid: "a-1",
      parent_tool_use_id: "toolu_agent",
      message: {
        id: "msg_1",
        model: "claude-haiku-test",
        content: [
          {
            type: "tool_use",
            id: "toolu_read",
            name: "Read",
            input: { file_path: "a" },
          },
        ],
      },
    });
    fake.push({
      type: "assistant",
      uuid: "a-2",
      parent_tool_use_id: null,
      message: { id: "msg_2", content: [{ type: "text", text: "hi" }] },
    });
    await settle();
    expect(h.named("assistant_content")).toMatchObject([
      { parent_tool_use_id: "toolu_agent", model: "claude-haiku-test" },
      { parent_tool_use_id: null, model: null },
    ]);
  });
});

describe("output backpressure", () => {
  it("reads no further SDK output until the host has taken what was written", async () => {
    let drain = () => {};
    let full = false;
    const h = harness(() =>
      full ? new Promise((resolve) => (drain = resolve)) : Promise.resolve(),
    );
    const fake = await h.open();
    full = true;
    const boundary = {
      type: "system",
      subtype: "compact_boundary",
      compact_metadata: { trigger: "auto", pre_tokens: 1 },
    };
    fake.push(boundary);
    fake.push(boundary);
    await settle();
    expect(h.named("compacted")).toHaveLength(1);

    full = false;
    drain();
    await settle();
    expect(h.named("compacted")).toHaveLength(2);
  });
});

describe("background tasks", () => {
  const frame = (subtype: string, extra: Record<string, unknown>) => ({
    type: "system",
    subtype,
    ...extra,
  });

  it("forwards a shell from its start to its end", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", {
        task_id: "sh-1",
        run_id: "run-1",
        tool_use_id: "toolu_sh",
        description: "npm test",
        task_type: "local_bash",
        parent_task_id: "agent-1",
        is_backgrounded: true,
      }),
    );
    fake.push(
      frame("task_progress", {
        task_id: "sh-1",
        run_id: "run-1",
        tool_use_id: "toolu_sh",
        description: "npm test",
        summary: "12 passing",
        usage: { total_tokens: 40, tool_uses: 2, duration_ms: 900 },
      }),
    );
    fake.push(
      frame("task_updated", {
        task_id: "sh-1",
        run_id: "run-1",
        patch: { description: "npm run test", is_backgrounded: false },
      }),
    );
    fake.push(
      frame("task_notification", {
        task_id: "sh-1",
        run_id: "run-1",
        tool_use_id: "toolu_sh",
        status: "failed",
        reason: "worker_restart",
        output_file: "/tmp/out/sh-1.log",
        summary: "npm test failed",
        exit_code: 2,
      }),
    );
    await settle();
    expect(h.named("sdk_message_unmapped")).toHaveLength(0);
    expect(h.named("background_task_started")).toEqual([
      expect.objectContaining({
        v: expect.anything(),
        generation: 1,
        task_id: "sh-1",
        run_id: "run-1",
        task_type: "local_bash",
        kind: "command",
        parent_task_id: "agent-1",
        tool_use_id: "toolu_sh",
        description: "npm test",
        command: null,
      }),
    ]);
    expect(h.named("background_task_started")[0]).not.toHaveProperty(
      "output_file",
    );
    expect(h.named("background_task_updated")).toMatchObject([
      {
        task_id: "sh-1",
        run_id: "run-1",
        description: "npm test",
        summary: "12 passing",
        tool_use_id: "toolu_sh",
        background: null,
        usage: { total_tokens: 40, tool_uses: 2, duration_ms: 900 },
      },
      {
        task_id: "sh-1",
        description: "npm run test",
        summary: null,
        background: false,
        usage: null,
      },
    ]);
    expect(h.named("background_task_ended")).toMatchObject([
      {
        task_id: "sh-1",
        run_id: "run-1",
        tool_use_id: "toolu_sh",
        status: "failed",
        reason: "worker_restart",
        summary: "npm test failed",
        output_file: "/tmp/out/sh-1.log",
        exit_code: 2,
      },
    ]);
  });

  it("classifies the kind from the task type", async () => {
    const h = harness();
    const fake = await h.open();
    const types: [string | undefined, string][] = [
      ["local_bash", "command"],
      ["monitor", "monitor"],
      ["monitor_mcp", "monitor"],
      ["mcp_task", "mcp_task"],
      ["local_workflow", "workflow"],
      ["daemon", "daemon"],
      ["remote_agent", "other"],
      [undefined, "other"],
    ];
    types.forEach(([task_type], index) =>
      fake.push(frame("task_started", { task_id: `t${index}`, task_type })),
    );
    await settle();
    expect(
      h.named("background_task_started").map((e) => [e.task_type, e.kind]),
    ).toEqual(types.map(([type, kind]) => [type ?? null, kind]));
  });

  const toolUse = (id: string, name: string) => ({
    type: "assistant",
    uuid: `a-${id}`,
    message: {
      id: `m-${id}`,
      model: "m",
      content: [{ type: "tool_use", id, name, input: {} }],
    },
  });

  it("classifies a task started by the Monitor tool as a monitor, whatever its task_type", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(toolUse("toolu_mon", "Monitor"));
    fake.push(toolUse("toolu_bash", "Bash"));
    fake.push(
      frame("task_started", {
        task_id: "mon-1",
        task_type: "local_bash",
        tool_use_id: "toolu_mon",
      }),
    );
    fake.push(
      frame("task_started", {
        task_id: "sh-1",
        task_type: "local_bash",
        tool_use_id: "toolu_bash",
      }),
    );
    fake.push(
      frame("background_tasks_changed", {
        tasks: [
          {
            task_id: "mon-1",
            task_type: "local_bash",
            tool_use_id: "toolu_mon",
          },
          {
            task_id: "mon-2",
            task_type: "local_bash",
            tool_use_id: "toolu_mon",
          },
        ],
      }),
    );
    await settle();
    expect(
      h.named("background_task_started").map((e) => [e.task_id, e.kind]),
    ).toEqual([
      ["mon-1", "monitor"],
      ["sh-1", "command"],
    ]);
    expect(
      (
        h.named("background_tasks_snapshot")[0]?.running as { kind: string }[]
      ).map((r) => r.kind),
    ).toEqual(["monitor", "monitor"]);
  });

  it("holds a foreground task back until it moves to the background", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", {
        task_id: "fg-1",
        task_type: "local_bash",
        is_backgrounded: false,
        description: "Count",
      }),
    );
    fake.push(
      frame("background_tasks_changed", {
        tasks: [
          { task_id: "fg-1", task_type: "local_bash", is_backgrounded: false },
        ],
      }),
    );
    fake.push(
      frame("task_notification", { task_id: "fg-gone", status: "completed" }),
    );
    await settle();
    expect(h.named("background_task_started")).toHaveLength(0);
    expect(h.named("background_tasks_snapshot")[0]?.running).toEqual([]);
    fake.push(
      frame("task_updated", {
        task_id: "fg-1",
        patch: { is_backgrounded: true },
      }),
    );
    fake.push(
      frame("task_notification", { task_id: "fg-1", status: "completed" }),
    );
    await settle();
    expect(h.named("background_task_started")).toMatchObject([
      { task_id: "fg-1", kind: "command", description: "Count" },
    ]);
    expect(h.named("background_task_ended")).toMatchObject([
      { task_id: "fg-1", status: "completed" },
    ]);
  });

  it("never reports a foreground task that ends in the foreground", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", {
        task_id: "fg-2",
        task_type: "local_bash",
        is_backgrounded: false,
      }),
    );
    fake.push(
      frame("task_notification", { task_id: "fg-2", status: "completed" }),
    );
    await settle();
    expect(h.named("background_task_started")).toHaveLength(0);
    expect(h.named("background_task_ended")).toHaveLength(0);
  });

  it("promotes a known foreground shell the snapshot lists, which carries no is_backgrounded", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", {
        task_id: "fg-3",
        task_type: "local_bash",
        is_backgrounded: false,
        description: "Count",
        command: "seq 9",
      }),
    );
    fake.push(
      frame("background_tasks_changed", {
        tasks: [{ task_id: "fg-3", task_type: "local_bash" }],
      }),
    );
    fake.push(
      frame("task_notification", { task_id: "fg-3", status: "completed" }),
    );
    await settle();
    expect(h.named("background_tasks_snapshot")).toMatchObject([
      {
        running: [
          {
            task_id: "fg-3",
            kind: "command",
            description: "Count",
            command: "seq 9",
          },
        ],
      },
    ]);
    expect(h.named("background_task_ended")).toMatchObject([
      { task_id: "fg-3" },
    ]);
  });

  it("lets a start say a Monitor is one after a snapshot listed it first, and keeps a Bash task a command", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(toolUse("toolu_mon", "Monitor"));
    fake.push(toolUse("toolu_bash", "Bash"));
    fake.push(
      frame("background_tasks_changed", {
        tasks: [
          { task_id: "mon-3", task_type: "local_bash" },
          { task_id: "sh-3", task_type: "local_bash" },
        ],
      }),
    );
    fake.push(
      frame("task_started", {
        task_id: "mon-3",
        task_type: "local_bash",
        tool_use_id: "toolu_mon",
      }),
    );
    fake.push(
      frame("task_started", {
        task_id: "sh-3",
        task_type: "local_bash",
        tool_use_id: "toolu_bash",
      }),
    );
    await settle();
    // The snapshot could not tell a Monitor from a shell; the starts say, and the host
    // corrects the kind of the same run.
    expect(
      (
        h.named("background_tasks_snapshot")[0]?.running as {
          task_id: string;
          kind: string;
        }[]
      ).map((r) => [r.task_id, r.kind]),
    ).toEqual([
      ["mon-3", "command"],
      ["sh-3", "command"],
    ]);
    expect(
      h.named("background_task_started").map((e) => [e.task_id, e.kind]),
    ).toEqual([
      ["mon-3", "monitor"],
      ["sh-3", "command"],
    ]);
  });

  it("keeps the current run registered when an older run ends", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", {
        task_id: "sh-4",
        task_type: "monitor",
        run_id: "r1",
      }),
    );
    fake.push(
      frame("task_started", {
        task_id: "sh-4",
        task_type: "monitor",
        run_id: "r2",
      }),
    );
    fake.push(
      frame("task_notification", {
        task_id: "sh-4",
        run_id: "r1",
        status: "stopped",
      }),
    );
    fake.push(
      frame("task_notification", {
        task_id: "sh-4",
        run_id: "r2",
        status: "completed",
        output_file: "/out",
      }),
    );
    await settle();
    expect(h.named("background_task_ended")).toMatchObject([
      {
        task_id: "sh-4",
        run_id: "r2",
        status: "completed",
        output_file: "/out",
      },
    ]);
  });

  it("keeps sub-agents on their own events", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", {
        task_id: "agent-1",
        task_type: "local_agent",
        description: "x",
      }),
    );
    fake.push(
      frame("task_notification", {
        task_id: "agent-1",
        status: "completed",
        output_file: "/x",
        summary: "done",
      }),
    );
    await settle();
    expect(h.named("sub_agent_started")).toHaveLength(1);
    expect(h.named("sub_agent_ended")).toHaveLength(1);
    expect(h.named("background_task_started")).toHaveLength(0);
    expect(h.named("background_task_ended")).toHaveLength(0);
  });

  it("drops frames for a task it never saw start", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(frame("task_updated", { task_id: "ghost", patch: {} }));
    fake.push(
      frame("task_notification", {
        task_id: "ghost",
        status: "completed",
        output_file: "/x",
        summary: "",
      }),
    );
    await settle();
    expect(h.named("sdk_message_unmapped")).toHaveLength(2);
    expect(h.named("background_task_ended")).toHaveLength(0);
  });

  it("forwards the live set, without agents or ambient tasks", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("background_tasks_changed", {
        tasks: [
          {
            task_id: "sh-1",
            run_id: "run-1",
            task_type: "local_bash",
            description: "npm test",
            parent_task_id: "agent-1",
          },
          { task_id: "mon-1", task_type: "monitor", description: "tail" },
          {
            task_id: "watch-1",
            task_type: "monitor",
            description: "watch",
            ambient: true,
          },
          { task_id: "agent-1", task_type: "local_agent", description: "a" },
        ],
      }),
    );
    fake.push(frame("background_tasks_changed", { tasks: [] }));
    await settle();
    expect(h.named("sdk_message_unmapped")).toHaveLength(0);
    expect(h.named("background_tasks_snapshot")).toMatchObject([
      {
        generation: 1,
        running: [
          {
            task_id: "sh-1",
            run_id: "run-1",
            kind: "command",
            parent_task_id: "agent-1",
            tool_use_id: null,
            description: "npm test",
            command: null,
          },
          {
            task_id: "mon-1",
            run_id: null,
            kind: "monitor",
            parent_task_id: null,
          },
        ],
      },
      { running: [] },
    ]);
  });

  it("follows a task first seen in a snapshot to its end, and never claims a sub-agent", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(
      frame("task_started", { task_id: "agent-2", task_type: "local_agent" }),
    );
    fake.push(
      frame("background_tasks_changed", {
        tasks: [
          { task_id: "sh-9", task_type: "local_bash", description: "make" },
          { task_id: "agent-2", task_type: "local_bash", description: "x" },
        ],
      }),
    );
    fake.push(
      frame("task_notification", {
        task_id: "sh-9",
        status: "failed",
        output_file: "/x",
        summary: "make failed",
      }),
    );
    await settle();
    expect(h.named("background_tasks_snapshot")).toMatchObject([
      { running: [{ task_id: "sh-9" }] },
    ]);
    expect(h.named("background_task_ended")).toMatchObject([
      { task_id: "sh-9", status: "failed" },
    ]);
    expect(h.named("sdk_message_unmapped")).toHaveLength(0);
  });

  it("stops a background task through the SDK", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(frame("task_started", { task_id: "sh-1", task_type: "monitor" }));
    await settle();
    await h.send({
      id: "one",
      cmd: "stop_task",
      generation: 1,
      task_id: "sh-1",
    });
    expect(fake.stopped).toEqual(["sh-1"]);
    expect(h.named("stop_task_result")).toMatchObject([
      { id: "one", task_id: "sh-1", outcome: "asked" },
    ]);
  });

  it("reads a task's output tail through get_task_output", async () => {
    const h = harness();
    const fake = await h.open();
    fake.requestReply = {
      output: "tail\n",
      total_bytes: 9000,
      truncated: true,
    };
    await h.send({
      id: "o1",
      cmd: "task_output",
      generation: 1,
      task_id: "sh-1",
    });
    expect(fake.requests).toEqual([
      { subtype: "get_task_output", task_id: "sh-1" },
    ]);
    expect(h.named("task_output_result")).toMatchObject([
      {
        id: "o1",
        generation: 1,
        task_id: "sh-1",
        outcome: "ok",
        output: "tail\n",
        total_bytes: 9000,
        truncated: true,
        message: null,
      },
    ]);
  });

  it("refuses a task output the SDK would not give", async () => {
    const h = harness();
    const fake = await h.open();
    fake.requestReply = new Error("no such task");
    await h.send({
      id: "o1",
      cmd: "task_output",
      generation: 1,
      task_id: "nope",
    });
    delete (fake as { request?: unknown }).request;
    await h.send({
      id: "o2",
      cmd: "task_output",
      generation: 1,
      task_id: "nope",
    });
    expect(h.named("task_output_result")).toMatchObject([
      {
        id: "o1",
        outcome: "refused",
        output: "",
        total_bytes: 0,
        truncated: false,
        message: "no such task",
      },
      { id: "o2", outcome: "refused" },
    ]);
  });
});

describe("steering a running turn", () => {
  const lifecycle = (uuid: string, state: string) => ({
    type: "command_lifecycle",
    command_uuid: uuid,
    state,
    session_id: "native-session",
  });
  const init = (capabilities: string[]) => ({
    type: "system",
    subtype: "init",
    session_id: "native-session",
    claude_code_version: "2.1.337",
    cwd: CWD,
    model: "claude-test",
    permissionMode: "default",
    capabilities,
  });

  it("sends a steer at priority now and an ordinary input without one", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    expect(h.named("command_rejected")).toHaveLength(0);
    expect(await fake.readInput()).not.toHaveProperty("priority");
    expect(await fake.readInput()).toMatchObject({ priority: "now" });
  });

  it("refuses a steer that does not also say it may join the active turn", async () => {
    const h = harness();
    await h.open();
    await h.send(submit("s1", { steer: true }));
    expect(h.named("command_rejected")).toMatchObject([
      { code: "invalid_command" },
    ]);
  });

  it("proves delivery only by a started lifecycle frame or an echoed uuid, never by completed", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await h.send(submit("s3", { steer: true, allow_active_turn: true }));
    const [, steer, echoed] = [
      await fake.readInput(),
      await fake.readInput(),
      await fake.readInput(),
    ];
    fake.push(lifecycle(steer.uuid as string, "queued"));
    fake.push(lifecycle(steer.uuid as string, "completed"));
    await settle();
    expect(h.named("input_processing")).toHaveLength(0);
    expect(h.named("input_rejected")).toHaveLength(0);

    fake.push(lifecycle(steer.uuid as string, "started"));
    fake.push({
      type: "system",
      subtype: "status",
      status: "requesting",
      user_message_uuids: [echoed.uuid],
    });
    await settle();
    expect(h.named("input_processing")).toMatchObject([
      { submission_ids: ["s2"] },
      { submission_ids: ["s3"] },
    ]);
  });

  it.each(["cancelled", "discarded", "refused"])(
    "rejects an unstarted steer the harness %s and keeps the turn's other inputs",
    async (state) => {
      const h = harness();
      const fake = await h.open();
      await h.send(submit("s1"));
      await h.send(submit("s2", { steer: true, allow_active_turn: true }));
      await fake.readInput();
      const steer = await fake.readInput();
      fake.push(lifecycle(steer.uuid as string, state));
      await settle();
      expect(h.named("input_rejected")).toMatchObject([
        { submission_ids: ["s2"], reason: state },
      ]);
      // Gone from the unresolved set: only s1 is left.
      await h.send(submit("s3"));
      expect(h.named("command_rejected")).toMatchObject([
        { code: "turn_active" },
      ]);
      fake.push(result(["unknown"]));
      await settle();
      expect(h.named("turn_result")[0]).toMatchObject({
        pending_submission_ids: ["s1"],
      });
    },
  );

  it("does not take a cancel after the input started for a rejection", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    const first = await fake.readInput();
    fake.push(lifecycle(first.uuid as string, "started"));
    fake.push(lifecycle(first.uuid as string, "cancelled"));
    await settle();
    expect(h.named("input_processing")).toMatchObject([
      { submission_ids: ["s1"] },
    ]);
    expect(h.named("input_rejected")).toHaveLength(0);
  });

  it("lets a new turn start once the host gave up on a steer that never started, without sending it again", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    const first = await fake.readInput();
    await fake.readInput();
    fake.push(
      result([first.uuid as string], { terminal_reason: "aborted_tools" }),
    );
    await settle();

    // The host ended the turn after waiting for s2 and says it let go of it.
    await h.send(submit("s3", { abandon_steers: ["s2"] }));
    expect(h.named("command_rejected")).toHaveLength(0);
    const next = await fake.readInput();
    expect(next).toMatchObject({ message: { content: "text of s3" } });
  });

  it("does not let go of a steer that started, or of an input that is not a steer", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await fake.readInput();
    const steer = await fake.readInput();
    fake.push(lifecycle(steer.uuid as string, "started"));
    await settle();
    await h.send(submit("s3", { abandon_steers: ["s1", "s2"] }));
    expect(h.named("command_rejected")).toMatchObject([
      { code: "turn_active" },
    ]);
  });

  it("names the steers a turn result leaves unconsumed", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    const first = await fake.readInput();
    await fake.readInput();
    // The aborted tool ends the first input's result before the steer starts.
    fake.push(
      result([first.uuid as string], { terminal_reason: "aborted_tools" }),
    );
    await settle();
    expect(h.named("turn_result")).toMatchObject([
      {
        submission_ids: ["s1"],
        pending_submission_ids: ["s2"],
        pending_steer_submission_ids: ["s2"],
      },
    ]);
  });

  it("stops with cancel_queued when Claude Code advertises it, and rejects what it cancelled", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(init(["interrupt_receipt_v1", "interrupt_cancel_queued_v1"]));
    await settle();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await fake.readInput();
    const steer = await fake.readInput();
    fake.push(lifecycle(steer.uuid as string, "queued"));
    await settle();
    fake.interruptReply = {
      still_queued: [],
      cancelled: [steer.uuid as string],
    };
    await h.send({ cmd: "interrupt", generation: 1 });
    expect(fake.interruptOptions).toEqual([{ cancelQueued: true }]);
    expect(h.named("input_rejected")).toMatchObject([
      { submission_ids: ["s2"], reason: "cancelled" },
    ]);
    expect(h.named("interrupt_result")).toMatchObject([
      { receipt: true, cancelled_submission_ids: ["s2"] },
    ]);
    // The lifecycle frame that follows does not reject it a second time.
    fake.push(lifecycle(steer.uuid as string, "cancelled"));
    await settle();
    expect(h.named("input_rejected")).toHaveLength(1);
  });

  it("cancels the queued steers one by one when Claude Code cannot cancel on interrupt", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(init(["interrupt_receipt_v1"]));
    await settle();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await fake.readInput();
    const steer = await fake.readInput();
    fake.push(lifecycle(steer.uuid as string, "queued"));
    await settle();
    fake.interruptReply = { still_queued: [steer.uuid as string, "cron-uuid"] };
    fake.cancellable.add(steer.uuid as string);
    await h.send({ cmd: "interrupt", generation: 1 });
    expect(fake.interruptOptions).toEqual([undefined]);
    // Every queued UUID is tried, not only the steers.
    expect(fake.asyncCancels).toEqual([steer.uuid, "cron-uuid"]);
    expect(h.named("input_rejected")).toMatchObject([
      { submission_ids: ["s2"], reason: "cancelled" },
    ]);
  });

  it("still reports an outcome when the session ends while Stop waits for a steer", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(init(["interrupt_receipt_v1", "interrupt_cancel_queued_v1"]));
    await settle();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await fake.readInput();
    await fake.readInput();

    const stopping = h.send({ id: "stop", cmd: "interrupt", generation: 1 });
    await settle();
    await h.send({ cmd: "close", generation: 1 });
    await stopping;
    await settle();

    expect(fake.interrupts).toBe(0);
    expect(h.named("interrupt_result")).toMatchObject([
      { id: "stop", receipt: false },
    ]);
  });

  it("drops a steer the SDK has not read yet when Stop arrives", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    await fake.readInput();
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await h.send({ cmd: "interrupt", generation: 1 });
    expect(h.named("input_rejected")).toMatchObject([
      { submission_ids: ["s2"], reason: "cancelled" },
    ]);
    // Closing the session shows nothing is left to be read.
    await h.send({ cmd: "close", generation: 1 });
    expect(h.named("session_ended")).toMatchObject([
      { unresolved_inputs: [{ submission_id: "s1" }] },
    ]);
  });

  it("lets a steer in flight reach Claude Code's queue before Stop interrupts", async () => {
    const h = harness();
    const fake = await h.open();
    fake.push(init(["interrupt_receipt_v1", "interrupt_cancel_queued_v1"]));
    await settle();
    await h.send(submit("s1"));
    await h.send(submit("s2", { steer: true, allow_active_turn: true }));
    await fake.readInput();
    const steer = await fake.readInput();
    fake.interruptReply = {
      still_queued: [],
      cancelled: [steer.uuid as string],
    };

    await h.send({ cmd: "interrupt", generation: 1 });
    // Handed to the SDK but not queued yet: the interrupt would miss it.
    expect(fake.interrupts).toBe(0);
    fake.push(lifecycle(steer.uuid as string, "queued"));
    await settle();
    expect(fake.interrupts).toBe(1);
    expect(h.named("input_rejected")).toMatchObject([
      { submission_ids: ["s2"] },
    ]);
  });

  it("reports main-agent chain entry uuids on input_handed_to_sdk and tool_result", async () => {
    const h = harness();
    const fake = await h.open();
    await h.send(submit("s1"));
    const input = await fake.readInput();
    expect(h.named("input_handed_to_sdk")).toMatchObject([
      { submission_id: "s1", uuid: input.uuid },
    ]);
    fake.push({
      type: "user",
      uuid: "uuid-main-tool-result",
      parent_tool_use_id: null,
      message: {
        role: "user",
        content: [
          { type: "tool_result", tool_use_id: "toolu_1", content: "ok" },
        ],
      },
    });
    fake.push({
      type: "user",
      uuid: "uuid-sidechain-tool-result",
      parent_tool_use_id: "toolu_agent",
      message: {
        role: "user",
        content: [
          { type: "tool_result", tool_use_id: "toolu_2", content: "sub ok" },
        ],
      },
    });
    await settle();
    expect(h.named("tool_result")).toMatchObject([
      {
        tool_use_id: "toolu_1",
        parent_tool_use_id: null,
        uuid: "uuid-main-tool-result",
      },
      {
        tool_use_id: "toolu_2",
        parent_tool_use_id: "toolu_agent",
        uuid: null,
      },
    ]);
  });

  it("forks a session before opening query when branch fields are supplied", async () => {
    const events: BridgeEvent[] = [];
    const queries: FakeQuery[] = [];
    const forkCalls: Array<{
      sessionId: string;
      options: { dir?: string; upToMessageId?: string } | undefined;
    }> = [];
    const bridge = createBridge({
      query: ({ prompt, options }) => {
        const fake = new FakeQuery(prompt, options);
        queries.push(fake);
        return fake;
      },
      forkSession: async (sessionId, options) => {
        forkCalls.push({ sessionId, options });
        return { sessionId: "forked-session-uuid" };
      },
      emit: (event) => events.push(event),
      diagnostic: () => {},
      readClaudeVersion: async () => "2.1.322 (Claude Code)",
      writable: async () => {},
    });
    bridge.handleLine(
      JSON.stringify({
        id: "open-1",
        cmd: "open",
        generation: 1,
        cwd: CWD,
        claude_executable: CLAUDE,
        branch_from_session_id: "source-session-uuid",
        up_to_message_id: "prev-turn-last-uuid",
      }),
    );
    await settle();
    expect(forkCalls).toEqual([
      {
        sessionId: "source-session-uuid",
        options: { dir: CWD, upToMessageId: "prev-turn-last-uuid" },
      },
    ]);
    expect(queries).toHaveLength(1);
    expect(queries[0]?.options.resume).toBe("forked-session-uuid");
    expect(events).toContainEqual(
      expect.objectContaining({
        event: "session_opened",
        id: "open-1",
        generation: 1,
        session_id: "forked-session-uuid",
      }),
    );
  });

  it("rejects open without starting query when forkSession fails or args are invalid", async () => {
    const events: BridgeEvent[] = [];
    const queries: FakeQuery[] = [];
    const bridge = createBridge({
      query: ({ prompt, options }) => {
        const fake = new FakeQuery(prompt, options);
        queries.push(fake);
        return fake;
      },
      forkSession: async () => {
        throw new Error("Message missing in session");
      },
      emit: (event) => events.push(event),
      diagnostic: () => {},
      readClaudeVersion: async () => "2.1.322 (Claude Code)",
      writable: async () => {},
    });
    bridge.handleLine(
      JSON.stringify({
        id: "bad-1",
        cmd: "open",
        generation: 1,
        cwd: CWD,
        claude_executable: CLAUDE,
        branch_from_session_id: "source-session-uuid",
      }),
    );
    bridge.handleLine(
      JSON.stringify({
        id: "bad-2",
        cmd: "open",
        generation: 1,
        cwd: CWD,
        claude_executable: CLAUDE,
        resume_session_id: "source-session-uuid",
        branch_from_session_id: "source-session-uuid",
        up_to_message_id: "prev-uuid",
      }),
    );
    bridge.handleLine(
      JSON.stringify({
        id: "fork-fail",
        cmd: "open",
        generation: 1,
        cwd: CWD,
        claude_executable: CLAUDE,
        branch_from_session_id: "source-session-uuid",
        up_to_message_id: "prev-uuid",
      }),
    );
    await settle();
    expect(queries).toHaveLength(0);
    expect(events).toMatchObject([
      { event: "command_rejected", id: "bad-1", code: "invalid_command" },
      { event: "command_rejected", id: "bad-2", code: "invalid_command" },
      {
        event: "command_rejected",
        id: "fork-fail",
        code: "sdk_error",
        message: "Message missing in session",
      },
    ]);
  });

  it("cancels a pending fork if close arrives before forkSession settles", async () => {
    const events: BridgeEvent[] = [];
    const queries: FakeQuery[] = [];
    let resolveFork!: (result: { sessionId: string }) => void;
    const bridge = createBridge({
      query: ({ prompt, options }) => {
        const fake = new FakeQuery(prompt, options);
        queries.push(fake);
        return fake;
      },
      forkSession: () =>
        new Promise((resolve) => {
          resolveFork = resolve;
        }),
      emit: (event) => events.push(event),
      diagnostic: () => {},
      readClaudeVersion: async () => "2.1.322 (Claude Code)",
      writable: async () => {},
    });
    bridge.handleLine(
      JSON.stringify({
        id: "open-1",
        cmd: "open",
        generation: 1,
        cwd: CWD,
        claude_executable: CLAUDE,
        branch_from_session_id: "source-session-uuid",
        up_to_message_id: "prev-uuid",
      }),
    );
    await settle();
    bridge.handleLine(
      JSON.stringify({ id: "close-1", cmd: "close", generation: 1 }),
    );
    resolveFork({ sessionId: "forked-late" });
    await settle();
    expect(queries).toHaveLength(0);
  });
});
