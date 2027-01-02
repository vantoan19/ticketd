// Translates host commands into Claude Agent SDK calls and SDK output into
// protocol events. It holds SDK objects and callbacks for one session at a time
// and nothing durable: the Rust host owns the queue, storage and process lifetime.

import { randomUUID } from "node:crypto";
import type {
  CanUseTool,
  ForkSessionOptions,
  ForkSessionResult,
  Options,
  PermissionResult,
  Query,
  SDKUserMessage,
} from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";
import {
  commandServer,
  DESIGN,
  DRAFT,
  isDesignTool,
  ruleName,
} from "./command-tool";
import { managedClaudeProcess } from "./managed-process";
import {
  PROTOCOL_VERSION,
  SDK_CLAUDE_CODE_VERSION,
  SDK_VERSION,
  commandSchema,
  type BridgeEvent,
  type BridgeEventBody,
  type Command,
  type ContentBlock,
  type ErrorInfo,
  type InputEvidence,
  type CommandOption,
  type ModelOption,
  type PermissionMode,
  type RejectionCode,
  type BackgroundTaskKind,
  type SubAgentTaskStatus,
  type ToolOutcome,
  type UsageReport,
  type UsageWindow,
} from "./protocol";

/** Characters kept from the end of one tool result; the host stores the last 1 MiB per output. */
export const MAX_TOOL_RESULT_CHARS = 1_048_576;
const MAX_PICTURE_PAYLOAD = 4 * 1024 * 1024;
const MAX_RESULT_PICTURES = 16;
// Leave room for the framing added around a bridge event by the writer.
const MAX_PICTURE_FRAME = 8 * 1024 * 1024 - 128;
/** Characters kept from an SDK frame the bridge has no event for. */
export const MAX_UNMAPPED_JSON_CHARS = 4096;
/** Characters kept of what a sub-agent was asked; the host shows it as its brief. */
export const MAX_SUB_AGENT_PROMPT_CHARS = 65_536;

/** The part of an SDK query handle the bridge uses. The SDK's `Query` satisfies it. */
export interface SdkQuery extends AsyncIterable<unknown> {
  interrupt(options?: {
    cancelQueued?: boolean;
  }): Promise<{ still_queued: string[]; cancelled?: string[] } | undefined>;
  /** Drops one queued input by uuid; true when it was still queued. */
  cancelAsyncMessage?(uuid: string): Promise<boolean>;
  initializationResult(): Promise<{
    claude_code_version?: string;
    models?: unknown[];
    // The SDK lists them as SlashCommand objects: name, description, argumentHint.
    commands?: unknown[];
    account?: unknown;
  }>;
  accountInfo?: Query["accountInfo"];
  usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET?: Query["usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET"];
  close(): void;
  /** Stops one running task; a `task_notification` with status `stopped` follows. */
  stopTask?(taskId: string): Promise<void>;
  /**
   * The SDK's control-request sender. It is not in the SDK's typings (`stopTask` and the
   * other `Query` methods call it), but `get_task_output` has no public method, so the
   * bridge calls it for that one request. Absent on a handle that lacks it.
   */
  request?(inner: { subtype: "get_task_output"; task_id: string }): Promise<{
    response?: unknown;
  }>;
  // Settings and context, from SDK 0.3.322's `Query`.
  setModel?(model?: string): Promise<void>;
  setPermissionMode?(mode: PermissionMode): Promise<void>;
  applyFlagSettings?(settings: {
    effortLevel: "low" | "medium" | "high" | "xhigh" | "max";
  }): Promise<void>;
  getContextUsage?(opts?: { detail?: "summary" | "full" }): Promise<unknown>;
}

export type QueryFn = (params: {
  prompt: AsyncIterable<SDKUserMessage>;
  options: Options;
}) => SdkQuery;

export type ForkSessionFn = (
  sessionId: string,
  options?: ForkSessionOptions,
) => Promise<ForkSessionResult>;

export interface BridgeDeps {
  query: QueryFn;
  forkSession?: ForkSessionFn;
  emit: (event: BridgeEvent) => void;
  /** Bounded diagnostics for stderr; never protocol data. */
  diagnostic: (text: string) => void;
  /** Runs `<executable> --version` and returns its output. Starts no session. */
  readClaudeVersion: (executable: string) => Promise<string>;
  /**
   * Settles once the host has taken what was written; SDK output is read no
   * further meanwhile, so a slow host holds Claude Code back instead of the
   * bridge buffering without bound. Returns `undefined` synchronously when the
   * output stream is not backpressured so streaming frames avoid extra ticks.
   */
  writable: () => void | Promise<void>;
}

type Json = Record<string, unknown>;

interface Submission {
  submissionId: string;
  evidence: InputEvidence;
  /** Sent at priority `now`, to join the running turn. */
  steer: boolean;
  /** Claude Code's `queued` lifecycle frame for it was seen: it holds the input. */
  queued: boolean;
}

interface PendingRequest {
  isQuestion: boolean;
  input: Json;
  suggestions: NonNullable<Parameters<CanUseTool>[2]["suggestions"]>;
  resolve: (result: PermissionResult) => void;
}

/** Session state the SDK callbacks need; it exists before the query handle does. */
interface SessionState {
  generation: number;
  /** Unresolved inputs by the uuid sent to Claude Code, in submission order. */
  submissions: Map<string, Submission>;
  /** Count of entries in `submissions` whose `evidence !== "processing"`. */
  unprocessedSubmissions: number;
  inputQueue: SDKUserMessage[];
  /** Claude Code advertised `interrupt_cancel_queued_v1` on `system/init`. */
  cancelQueuedOnInterrupt: boolean;
  /** Waiting for a `queued` lifecycle frame, by uuid. */
  queuedWaiters: Set<() => void>;
  wakeInput: (() => void) | undefined;
  requests: Map<string, PendingRequest>;
  /** Content block indices of the thinking blocks being streamed. */
  thinking: Set<number>;
  /**
   * The tasks that started as sub-agents (agent-kind), by task id. `task_updated` and
   * `task_notification` do not say what kind of task they are about.
   */
  subAgents: Set<string>;
  /**
   * Non-agent background tasks forwarded as `background_task_started`, by task id, with the
   * run the bridge last saw for each (null when the frames name none).
   */
  backgroundTasks: Map<string, string | null>;
  /** Ambient or transcript-less tasks: their later frames are dropped too. */
  excludedTasks: Set<string>;
  /**
   * Tasks that started in the foreground (`is_backgrounded: false`) by task id, with their
   * start frame. They are not background tasks until a `task_updated` moves them.
   */
  foregroundTasks: Map<string, Json>;
  /** The tool name of every tool_use block seen, by tool_use id (to tell Monitor apart). */
  toolNames: Map<string, string>;
  /** Ends what a tool of this bridge still runs when the session ends. */
  stop: AbortController;
  ended: boolean;
}

interface Session extends SessionState {
  query: SdkQuery;
}

const SUB_AGENT_TASK_STATUSES: readonly SubAgentTaskStatus[] = [
  "pending",
  "running",
  "completed",
  "failed",
  "killed",
  "paused",
];

const isObject = (value: unknown): value is Json =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const text = (value: unknown) => (typeof value === "string" ? value : null);
const number = (value: unknown) => (typeof value === "number" ? value : null);
const strings = (value: unknown) =>
  Array.isArray(value) ? value.filter((item) => typeof item === "string") : [];

const resetTimestamp = z.iso.datetime({ offset: true });

function usageWindow(
  label: string,
  value: unknown,
  scope?: UsageWindow["scope"],
): UsageWindow[] {
  if (!isObject(value)) return [];
  const percent = number(value.utilization);
  if (
    percent === null ||
    !Number.isFinite(percent) ||
    percent < 0 ||
    percent > 100
  )
    return [];
  const reset = resetTimestamp.safeParse(value.resets_at);
  const seconds = reset.success
    ? Math.floor(Date.parse(reset.data) / 1000)
    : NaN;
  return [
    {
      label,
      used_percent: percent,
      resets_at: seconds >= 0 && seconds <= 253402300799 ? seconds : null,
      ...(scope && { scope }),
    },
  ];
}

function usageText(value: unknown, maxLength: number) {
  const candidate = text(value)?.trim();
  return candidate &&
    candidate.length <= maxLength &&
    !/\p{Cc}/u.test(candidate)
    ? candidate
    : null;
}

/** Normalizes plan labels across `accountInfo` ("Claude Max") and `usage` ("claude_max"). */
function planKey(plan: string) {
  return plan
    .trim()
    .toLowerCase()
    .replace(/^claude[\s_-]+/, "")
    .replace(/[\s_-]+/g, " ");
}

function isSignedOutAccount(info: unknown): boolean {
  if (!isObject(info)) return false;
  const field = (name: string) => {
    const value = text(info[name]);
    return value !== null && value !== "" ? value : null;
  };
  const provider = field("apiProvider");
  if (provider !== null && provider !== "firstParty") return false;
  if (field("subscriptionType") !== null) return false;
  const apiKey = field("apiKeySource");
  if (apiKey !== null && apiKey !== "none") return false;
  return field("tokenSource") === "none";
}

function usageReport(info: unknown, report: unknown): UsageReport {
  if (isSignedOutAccount(info)) {
    return { state: "signed_out", account: null, plan: null, windows: [] };
  }
  const account = isObject(info) ? usageText(info.email, 254) : null;
  const accountPlan = isObject(info)
    ? usageText(info.subscriptionType, 100)
    : null;
  const reportedPlan = isObject(report)
    ? usageText(report.subscription_type, 100)
    : null;
  if (
    accountPlan &&
    reportedPlan &&
    planKey(accountPlan) !== planKey(reportedPlan)
  )
    return { state: "unavailable", account: null, plan: null, windows: [] };
  const plan = reportedPlan ?? accountPlan;
  const windows: UsageWindow[] = [];
  if (
    isObject(report) &&
    report.rate_limits_available === true &&
    isObject(report.rate_limits)
  ) {
    const limits = report.rate_limits;
    windows.push(
      ...usageWindow("Session", limits.five_hour, "account"),
      ...usageWindow("Weekly", limits.seven_day, "account"),
    );
    const anonymous = new Map<string, UsageWindow>();
    const identified = new Map<string, UsageWindow>();
    for (const window of [
      ...usageWindow("Opus weekly", limits.seven_day_opus, { model: null }),
      ...usageWindow("Sonnet weekly", limits.seven_day_sonnet, { model: null }),
    ]) {
      anonymous.set(window.label.toLowerCase(), window);
    }
    if (Array.isArray(limits.model_scoped)) {
      for (const bucket of limits.model_scoped.filter(isObject)) {
        const name = usageText(bucket.display_name, 100);
        if (name) {
          const model = usageText(bucket.model_id, 200);
          for (const window of usageWindow(`${name} weekly`, bucket, {
            model,
          })) {
            if (model) identified.set(model, window);
            else anonymous.set(window.label.toLowerCase(), window);
          }
        }
      }
    }
    for (const window of identified.values()) {
      anonymous.delete(window.label.toLowerCase());
    }
    windows.push(...anonymous.values(), ...identified.values());
  }
  return {
    state: windows.length ? "reported" : "not_reported",
    account,
    plan: plan ? plan.charAt(0).toUpperCase() + plan.slice(1) : null,
    windows,
  };
}

function lineCount(content: string): number {
  if (content.length === 0) return 0;
  const end =
    content.charCodeAt(content.length - 1) === 10
      ? content.length - 1
      : content.length;
  let count = 1;
  let pos = 0;
  while (pos < end) {
    const nl = content.indexOf("\n", pos);
    if (nl === -1 || nl >= end) break;
    count += 1;
    pos = nl + 1;
  }
  return count;
}

/** Lines a reported patch adds and removes. */
function patchCounts(hunks: unknown) {
  if (!Array.isArray(hunks)) return null;
  let added = 0;
  let removed = 0;
  for (const hunk of hunks) {
    if (!isObject(hunk) || !Array.isArray(hunk.lines)) return null;
    for (const line of strings(hunk.lines)) {
      if (line.startsWith("+")) added += 1;
      else if (line.startsWith("-")) removed += 1;
    }
  }
  return { added, removed };
}

/** Keep complete reported edits within the host's separate applied-edit budget. */
function filePatch(hunks: unknown, created: string | null): string | undefined {
  const maxBytes = 255 * 1024;
  if (created !== null) {
    if (created.length === 0 || created.length > maxBytes) return undefined;
    const lines = created.replace(/\n$/, "").split("\n");
    const finalNewline = created.endsWith("\n")
      ? ""
      : "\\ No newline at end of file\n";
    const patch = `@@ -0,0 +1,${lines.length} @@\n${lines.map((line) => `+${line}\n`).join("")}${finalNewline}`;
    return Buffer.byteLength(JSON.stringify(patch)) <= maxBytes
      ? patch
      : undefined;
  }
  if (!Array.isArray(hunks) || hunks.length === 0) return undefined;
  let patch = "";
  for (const hunk of hunks) {
    if (!isObject(hunk) || !Array.isArray(hunk.lines)) return undefined;
    const coordinates = [
      hunk.oldStart,
      hunk.oldLines,
      hunk.newStart,
      hunk.newLines,
    ];
    if (
      !coordinates.every(
        (value) =>
          typeof value === "number" &&
          Number.isSafeInteger(value) &&
          value >= 0,
      )
    )
      return undefined;
    patch += `@@ -${String(hunk.oldStart)},${String(hunk.oldLines)} +${String(hunk.newStart)},${String(hunk.newLines)} @@\n`;
    for (const line of hunk.lines) {
      if (
        typeof line !== "string" ||
        line.includes("\n") ||
        patch.length + line.length > maxBytes
      )
        return undefined;
      patch += `${line}\n`;
    }
  }
  return Buffer.byteLength(JSON.stringify(patch)) <= maxBytes
    ? patch
    : undefined;
}

/**
 * The part of a tool's structured result the host shows, recognized by shape:
 * Edit/Write/MultiEdit report `filePath` and `structuredPatch`; the task tools
 * report their task or tasks. Anything else is not forwarded.
 */
export function toolOutcome(result: Json): ToolOutcome | null {
  if (isPicturePayload(result)) return null;
  const path = text(result.filePath);
  if (path !== null && "structuredPatch" in result) {
    const change =
      result.type === "create" || result.type === "update" ? result.type : null;
    const content = text(result.content);
    const counts =
      change === "create" && content !== null
        ? { added: lineCount(content), removed: 0 }
        : patchCounts(result.structuredPatch);
    const patch = filePatch(
      result.structuredPatch,
      change === "create" ? content : null,
    );
    return {
      kind: "file",
      path,
      change,
      added_lines: counts?.added ?? null,
      removed_lines: counts?.removed ?? null,
      ...(patch === undefined ? {} : { patch }),
    };
  }
  const task = isObject(result.task) ? result.task : null;
  if (task && text(task.id) && text(task.subject)) {
    return {
      kind: "task_created",
      task_id: text(task.id) ?? "",
      subject: text(task.subject) ?? "",
    };
  }
  if (Array.isArray(result.tasks)) {
    return {
      kind: "task_list",
      tasks: result.tasks.filter(isObject).flatMap((entry) => {
        const id = text(entry.id);
        const subject = text(entry.subject);
        const status = text(entry.status);
        return id && subject && status ? [{ id, subject, status }] : [];
      }),
    };
  }
  if (text(result.taskId) && typeof result.success === "boolean") {
    return {
      kind: "task_updated",
      task_id: text(result.taskId) ?? "",
      success: result.success,
    };
  }
  return null;
}

function isPicturePayload(value: unknown): boolean {
  return (
    isObject(value) &&
    (value.type === "image" ||
      (text(value.media_type)?.startsWith("image/") === true &&
        "data" in value))
  );
}

function commandOption(command: Json): CommandOption[] {
  const name = text(command.name);
  if (!name) return [];
  return [{ name, description: text(command.description) || null }];
}

function modelOption(model: Json): ModelOption[] {
  const value = text(model.value);
  if (!value) return [];
  return [
    {
      value,
      resolved_model: text(model.resolvedModel),
      display_name: text(model.displayName) ?? value,
      description: text(model.description) ?? "",
      effort_levels:
        model.supportsEffort === false
          ? []
          : strings(model.supportedEffortLevels),
    },
  ];
}

const errorInfo = (error: unknown): ErrorInfo =>
  error instanceof Error
    ? { name: error.name, message: error.message }
    : { name: "Error", message: String(error) };

export function createBridge(deps: BridgeDeps) {
  let session: Session | undefined;
  let pendingFork: { generation: number; cancelled: boolean } | undefined;
  let lastGeneration = -1;
  let requestCounter = 0;
  const probes = new Set<() => void>();

  const emit = (body: BridgeEventBody) =>
    deps.emit({ v: PROTOCOL_VERSION, ...body });

  const reject = (id: string | null, code: RejectionCode, message: string) =>
    emit({ event: "command_rejected", id, code, message });

  function handleLine(line: string) {
    if (line.trim() === "") return;
    let raw: unknown;
    try {
      raw = JSON.parse(line);
    } catch (error) {
      return reject(null, "invalid_json", errorInfo(error).message);
    }
    const id = isObject(raw) ? text(raw.id) : null;
    const parsed = commandSchema.safeParse(raw);
    if (!parsed.success) {
      return reject(id, "invalid_command", parsed.error.message);
    }
    const command = parsed.data;
    switch (command.cmd) {
      case "hello":
        return hello(command);
      case "inspect":
        return void inspect(command);
      case "open":
        return open(command);
      case "options":
        return void listOptions(command);
      case "usage":
        return void readUsage(command);
      case "probe":
        return void runProbe(command);
      default: {
        const current = session;
        if (
          command.cmd === "close" &&
          !current &&
          pendingFork?.generation === command.generation
        ) {
          pendingFork.cancelled = true;
          return;
        }
        if (!current || current.generation !== command.generation) {
          return current || command.generation <= lastGeneration
            ? reject(command.id, "stale_generation", "not the open generation")
            : reject(command.id, "no_session", "no session is open");
        }
        switch (command.cmd) {
          case "submit":
            return submit(current, command);
          case "respond":
            return respond(current, command);
          case "interrupt":
            return interrupt(current, command);
          case "stop_task":
            return void stopTask(current, command);
          case "task_output":
            return void taskOutput(current, command);
          case "set_setting":
            return void setSetting(current, command);
          case "close":
            return endSession(current, "closed", null);
        }
      }
    }
  }

  function hello(command: Extract<Command, { cmd: "hello" }>) {
    if (command.protocol !== PROTOCOL_VERSION) {
      return reject(
        command.id,
        "unsupported_protocol",
        `this bridge speaks protocol ${PROTOCOL_VERSION}`,
      );
    }
    emit({
      event: "hello",
      id: command.id,
      protocol: PROTOCOL_VERSION,
      managed_process_markers: 2,
      sdk_version: SDK_VERSION,
      sdk_claude_code_version: SDK_CLAUDE_CODE_VERSION,
    });
  }

  async function inspect(command: Extract<Command, { cmd: "inspect" }>) {
    let version: string | null = null;
    let error: string | null = null;
    try {
      const output = await deps.readClaudeVersion(command.claude_executable);
      version = /^\s*(\d+\.\d+\.\d+)/.exec(output)?.[1] ?? null;
      if (!version) error = "unrecognized version output";
    } catch (cause) {
      error = errorInfo(cause).message;
    }
    emit({
      event: "inspection",
      id: command.id,
      claude_executable: command.claude_executable,
      claude_version: version,
      sdk_version: SDK_VERSION,
      sdk_claude_code_version: SDK_CLAUDE_CODE_VERSION,
      pairing:
        version === null
          ? "unknown"
          : version === SDK_CLAUDE_CODE_VERSION
            ? "matched"
            : "mismatched",
      error,
    });
  }

  /**
   * A read-only query that starts without a Chat or a prompt. Hooks, MCP and
   * persistence are disabled. Closing the host's input also releases pending probes.
   */
  async function probeWithoutPrompt<Result>(
    executable: string,
    settings: Partial<Options>,
    read: (query: SdkQuery) => Promise<Result>,
  ): Promise<Result> {
    const abort = new AbortController();
    const end: IteratorResult<SDKUserMessage> = {
      done: true,
      value: undefined,
    };
    const prompt: AsyncIterable<SDKUserMessage> = {
      [Symbol.asyncIterator]: () => ({
        next: () =>
          abort.signal.aborted
            ? Promise.resolve(end)
            : new Promise((resolve) =>
                abort.signal.addEventListener("abort", () => resolve(end), {
                  once: true,
                }),
              ),
      }),
    };
    const query = deps.query({
      prompt,
      options: {
        pathToClaudeCodeExecutable: executable,
        abortController: abort,
        persistSession: false,
        settingSources: ["user", "project", "local"],
        settings: { disableAllHooks: true },
        allowedTools: [],
        mcpServers: {},
        strictMcpConfig: true,
        stderr: deps.diagnostic,
        ...settings,
      },
    });
    const close = () => {
      if (!probes.delete(close)) return;
      abort.abort();
      query.close();
    };
    probes.add(close);
    try {
      return await read(query);
    } finally {
      close();
    }
  }

  async function listOptions(command: Extract<Command, { cmd: "options" }>) {
    let models: ModelOption[] = [];
    let account: Extract<BridgeEventBody, { event: "options" }>["account"] =
      null;
    let error: string | null = null;
    try {
      const init = await probeWithoutPrompt(
        command.claude_executable,
        {},
        (query) => query.initializationResult(),
      );
      models = (init.models ?? []).filter(isObject).flatMap(modelOption);
      const info: unknown = (init as { account?: unknown }).account;
      if (isObject(info))
        account = {
          subscription_type: text(info.subscriptionType),
          token_source: text(info.tokenSource),
          api_key_source: text(info.apiKeySource),
          api_provider: text(info.apiProvider),
        };
    } catch (cause) {
      error = errorInfo(cause).message;
    }
    emit({ event: "options", id: command.id, models, account, error });
  }

  async function readUsage(command: Extract<Command, { cmd: "usage" }>) {
    let report: UsageReport;
    try {
      report = await probeWithoutPrompt(
        command.claude_executable,
        // Only the user's sign-in/settings apply to this account-level check.
        // The usage probe never forwards native stderr or account-bearing errors.
        { settingSources: ["user"], tools: [], stderr: () => {} },
        async (query) => {
          const [info, nativeResult] = await Promise.all([
            query.accountInfo?.().catch(() => null),
            Promise.resolve()
              .then(() =>
                query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET?.(
                  { skipBehaviors: true },
                ),
              )
              .then(
                (native) => ({ ok: true as const, native }),
                () => ({ ok: false as const }),
              ),
          ]);
          if (nativeResult.ok) {
            return usageReport(info, nativeResult.native);
          }
          // Account info comes from the same SDK session independently of limits.
          const fallback = usageReport(info, null);
          return fallback.state === "signed_out"
            ? fallback
            : { ...fallback, state: "unavailable" };
        },
      );
    } catch {
      report = { state: "unavailable", account: null, plan: null, windows: [] };
    }
    emit({ event: "usage", id: command.id, ...report });
  }

  async function runProbe(command: Extract<Command, { cmd: "probe" }>) {
    const includeUsage = command.include_usage !== false;
    let models: ModelOption[] = [];
    let account: Extract<BridgeEventBody, { event: "probe" }>["account"] = null;
    let usage: UsageReport | null = includeUsage
      ? { state: "unavailable", account: null, plan: null, windows: [] }
      : null;
    let error: string | null = null;
    try {
      await probeWithoutPrompt(
        command.claude_executable,
        // Always silence stderr because probe reads account metadata (ADR 0017).
        includeUsage
          ? { settingSources: ["user"], tools: [], stderr: () => {} }
          : { stderr: () => {} },
        async (query) => {
          const [init, accountInfo] = await Promise.all([
            query.initializationResult(),
            includeUsage && typeof query.accountInfo === "function"
              ? query.accountInfo().catch(() => null)
              : Promise.resolve(null),
          ]);
          models = (init.models ?? []).filter(isObject).flatMap(modelOption);
          const initAccount: unknown = (init as { account?: unknown }).account;
          const rawAccount = isObject(accountInfo)
            ? accountInfo
            : isObject(initAccount)
              ? initAccount
              : includeUsage
                ? null
                : await query.accountInfo?.().catch(() => null);
          if (isObject(rawAccount)) {
            account = {
              subscription_type: text(rawAccount.subscriptionType),
              token_source: text(rawAccount.tokenSource),
              api_key_source: text(rawAccount.apiKeySource),
              api_provider: text(rawAccount.apiProvider),
            };
          }
          if (includeUsage) {
            if (command.include_rate_limits === false) {
              usage = usageReport(rawAccount, null);
            } else if (isSignedOutAccount(rawAccount)) {
              usage = {
                state: "signed_out",
                account: null,
                plan: null,
                windows: [],
              };
            } else {
              try {
                const native =
                  await query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET?.(
                    { skipBehaviors: true },
                  );
                usage = usageReport(rawAccount, native);
              } catch {
                const fallback = usageReport(rawAccount, null);
                usage =
                  fallback.state === "signed_out"
                    ? fallback
                    : { ...fallback, state: "unavailable" };
              }
            }
          }
        },
      );
    } catch (cause) {
      error = includeUsage
        ? "Claude Code could not complete the probe"
        : errorInfo(cause).message;
    }
    emit({ event: "probe", id: command.id, models, account, usage, error });
  }

  function open(command: Extract<Command, { cmd: "open" }>) {
    if (session || pendingFork) {
      return reject(
        command.id,
        "session_exists",
        "close the open session first",
      );
    }
    if (command.generation <= lastGeneration) {
      return reject(command.id, "stale_generation", "generation already used");
    }
    if (command.branch_from_session_id && command.up_to_message_id) {
      if (!deps.forkSession) {
        return reject(
          command.id,
          "sdk_error",
          "branching is not supported by this bridge",
        );
      }
      const fork = { generation: command.generation, cancelled: false };
      pendingFork = fork;
      lastGeneration = command.generation;
      void deps
        .forkSession(command.branch_from_session_id, {
          dir: command.cwd,
          upToMessageId: command.up_to_message_id,
        })
        .then(
          (result) => {
            if (pendingFork === fork) pendingFork = undefined;
            if (fork.cancelled || session) return;
            openWithSession(command, result.sessionId, result.sessionId);
          },
          (error: unknown) => {
            if (pendingFork === fork) pendingFork = undefined;
            if (fork.cancelled) return;
            reject(command.id, "sdk_error", errorInfo(error).message);
          },
        );
      return;
    }
    openWithSession(command, command.resume_session_id, undefined);
  }

  /**
   * The rule that lets Claude Code edit inside `folder` without asking. `//` starts
   * an absolute path, and a Windows path is matched as `/c/...`.
   */
  function editRule(folder: string) {
    const path = folder
      .replace(/\\/g, "/")
      .replace(/^([A-Za-z]):/, (_, drive: string) => `/${drive.toLowerCase()}`);
    return `Edit(/${path}/**)`;
  }

  function openWithSession(
    command: Extract<Command, { cmd: "open" }>,
    resumeSessionId: string | undefined,
    openedSessionId: string | undefined,
  ) {
    const state: SessionState = {
      generation: command.generation,
      submissions: new Map(),
      unprocessedSubmissions: 0,
      inputQueue: [],
      cancelQueuedOnInterrupt: false,
      queuedWaiters: new Set(),
      wakeInput: undefined,
      requests: new Map(),
      thinking: new Set(),
      subAgents: new Set(),
      backgroundTasks: new Map(),
      excludedTasks: new Set(),
      foregroundTasks: new Map(),
      toolNames: new Map(),
      ended: false,
      stop: new AbortController(),
    };
    const managed = command.managed_process_markers
      ? managedClaudeProcess(
          command.claude_executable,
          command.managed_process_markers,
          deps.diagnostic,
        )
      : undefined;
    const options: Options = {
      cwd: command.cwd,
      ...(managed && {
        spawnClaudeCodeProcess: managed,
        // The SDK skips its automatic native debug file with a custom spawn.
        // Keep Claude Code's own per-session debug logs enabled on request.
        debug: ["1", "true", "yes", "on"].includes(
          (process.env.DEBUG_CLAUDE_AGENT_SDK ?? "").trim().toLowerCase(),
        ),
      }),
      // Always the user's installed Claude Code, never a binary bundled with the SDK.
      pathToClaudeCodeExecutable: command.claude_executable,
      // The SDK defaults to an empty system prompt; these keep Claude Code's own
      // prompt, settings, CLAUDE.md, skills, plugins, hooks and MCP configuration.
      systemPrompt: { type: "preset", preset: "claude_code" },
      settingSources: ["user", "project", "local"],
      includePartialMessages: true,
      // The Agent's scratchpad, for this session only: nothing is saved to the
      // person's settings, and the project still asks as their settings say.
      ...(command.scratchpad && {
        additionalDirectories: [command.scratchpad],
        allowedTools: [editRule(command.scratchpad)],
      }),
      // Added to the person's own servers, never instead of them.
      ...(command.design_tool &&
        !command.unattended && {
          mcpServers: {
            [DESIGN.name]: commandServer(
              DESIGN,
              command.design_tool,
              command.cwd,
              state.stop.signal,
            ),
          },
        }),
      // Claude Code asks here only when the person's own rules and hooks have not
      // decided, so what they deny stays denied.
      canUseTool: (toolName, input, context) =>
        command.design_tool && isDesignTool(toolName, context.mcpServer)
          ? Promise.resolve({ behavior: "allow", updatedInput: input })
          : requestDecision(state, toolName, input, context),
      stderr: deps.diagnostic,
      ...(resumeSessionId && { resume: resumeSessionId }),
      ...(command.model && { model: command.model }),
      ...(command.effort && { effort: command.effort }),
      ...(command.permission_mode && {
        permissionMode: command.permission_mode,
      }),
      // Full access stays one of the person's choices for the whole session:
      // Claude Code switches into it later only for a process started with this.
      // It makes the mode available, never the mode in effect.
      ...(!command.unattended && { allowDangerouslySkipPermissions: true }),
      // Claude Code leaves Artifacts off for a session an SDK host starts unless
      // CLAUDE_CODE_ARTIFACT is set, so a Chat would have no Artifact tool and
      // could not publish an artifact. A Chat is the person's own session, as in
      // the terminal, so it is turned on; a value the person set themselves is
      // kept, and `enableArtifact: false` in their settings still turns it off.
      // The SDK replaces the environment when `env` is given, so the bridge's own
      // (with the ticketd CLI's folder on PATH) is passed on whole.
      ...(!command.unattended && {
        env: {
          ...process.env,
          CLAUDE_CODE_ARTIFACT: process.env.CLAUDE_CODE_ARTIFACT ?? "1",
          ...(command.isolate_memory && {
            CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1",
          }),
        },
      }),
      // Last, so nothing above changes how an unattended session runs.
      ...(command.unattended && {
        permissionMode: "dontAsk" as const,
        // The agent's allowlist is the whole of what it may do, so none of the
        // person's user, project or local settings are loaded: an allow rule there
        // would widen it. This also leaves out their hooks, CLAUDE.md, and any
        // sign-in or environment set through those files. Settings an
        // administrator manages still apply.
        settingSources: [],
        // The agent's file tools stay in the step's folder (its working directory,
        // and no other is added): Claude Code refuses Read, Glob, Grep and LSP
        // outside it, and Edit, Write and NotebookEdit there, in every mode and
        // whatever an allow rule says. Shell commands Claude Code recognizes as
        // reading a path outside it are asked about, so "don't ask" denies them
        // (#387 3B1; settings reference, `permissions.block*OutsideWorkingDirectories`).
        settings: {
          permissions: {
            blockReadsOutsideWorkingDirectories: true,
            blockWritesOutsideWorkingDirectories: true,
          },
        },
        // None of the person's MCP servers, claude.ai connectors or skills
        // either: the agent has Claude Code's own tools and nothing they added. The Chat
        // that builds a template has ticketd's tool for its draft.
        mcpServers: command.draft_tool
          ? {
              [DRAFT.name]: commandServer(
                DRAFT,
                command.draft_tool,
                command.cwd,
                state.stop.signal,
              ),
            }
          : {},
        strictMcpConfig: true,
        skills: [],
        // The SDK replaces the environment when `env` is given, so the bridge's
        // own (with the ticketd CLI's folder on PATH) is passed on whole.
        env: { ...process.env, ENABLE_CLAUDEAI_MCP_SERVERS: "false" },
        allowedTools: [
          ...command.unattended.allowed_tools,
          ...(command.draft_tool ? [ruleName(DRAFT)] : []),
          ...(command.scratchpad ? [editRule(command.scratchpad)] : []),
        ],
        disallowedTools: command.unattended.disallowed_tools,
        maxTurns: command.unattended.max_turns,
        ...(command.unattended.model && { model: command.unattended.model }),
        // "Don't ask" denies before this is reached. Should a request arrive
        // anyway, it is denied here: nobody is there for the host to ask.
        canUseTool: async () => ({
          behavior: "deny" as const,
          message: "This tool is not among the agent's allowed tools.",
        }),
      }),
    };
    let opening: Session;
    try {
      const query = deps.query({ prompt: produceInput(state), options });
      opening = Object.assign(state, { query });
    } catch (error) {
      return reject(command.id, "sdk_error", errorInfo(error).message);
    }
    session = opening;
    lastGeneration = command.generation;
    emit({
      event: "session_opened",
      id: command.id,
      generation: command.generation,
      ...(openedSessionId && { session_id: openedSessionId }),
    });
    void readOutput(opening);
    void opening.query.initializationResult().then(
      async (init) => {
        // The probe uses only the user's settings. This query uses the Chat's
        // folder and all its settings, and is the one that will take the input.
        const observed = command.read_opening_account
          ? ((await opening.query.accountInfo?.().catch(() => null)) ??
            init.account)
          : null;
        if (opening.ended) return;
        emit({
          event: "session_initialized",
          generation: opening.generation,
          claude_code_version: init.claude_code_version ?? null,
          models: (init.models ?? []).filter(isObject).flatMap(modelOption),
          commands: (init.commands ?? [])
            .filter(isObject)
            .flatMap(commandOption),
          ...(command.read_opening_account && {
            opening_account: {
              email: isObject(observed) ? usageText(observed.email, 254) : null,
              signed_out: isSignedOutAccount(observed),
            },
          }),
        });
        reportContextUsage(opening);
      },
      (error: unknown) => {
        // A lost process also ends the output stream, which reports the loss.
        if (opening.ended) return;
        emit({
          event: "sdk_error",
          generation: opening.generation,
          source: "initialize",
          error: errorInfo(error),
        });
      },
    );
  }

  /**
   * The held-open input stream. The SDK reads it for the whole session, so its
   * consumption is not a per-message receipt; the only thing observable here is
   * the moment the SDK takes a message.
   */
  async function* produceInput(
    current: SessionState,
  ): AsyncGenerator<SDKUserMessage> {
    for (;;) {
      while (current.inputQueue.length === 0 && !current.ended) {
        await new Promise<void>((resolve) => (current.wakeInput = resolve));
      }
      const message = current.inputQueue.shift();
      if (current.ended || !message) return;
      const submission = current.submissions.get(message.uuid ?? "");
      if (submission) {
        submission.evidence = "handed_to_sdk";
        emit({
          event: "input_handed_to_sdk",
          generation: current.generation,
          submission_id: submission.submissionId,
          uuid: message.uuid ?? null,
        });
      }
      yield message;
    }
  }

  function submit(
    current: Session,
    command: Extract<Command, { cmd: "submit" }>,
  ) {
    // A steer the host gave up on is no longer the turn's input. Only one that never
    // started is let go: it stays wherever Claude Code holds it, uncertain.
    for (const [uuid, held] of current.submissions) {
      if (
        held.steer &&
        held.evidence !== "processing" &&
        command.abandon_steers?.includes(held.submissionId)
      ) {
        current.submissions.delete(uuid);
        current.unprocessedSubmissions -= 1;
      }
    }
    const unresolved = [...current.submissions.values()];
    if (unresolved.some((s) => s.submissionId === command.submission_id)) {
      return reject(
        command.id,
        "duplicate_submission",
        "submission is unresolved",
      );
    }
    if (unresolved.length > 0 && !command.allow_active_turn) {
      return reject(command.id, "turn_active", "a turn is active");
    }
    let content: Extract<
      SDKUserMessage["message"],
      { role: "user" }
    >["content"] = command.text;
    if (command.context?.length || command.attachments?.length) {
      content = [];
      for (const part of command.context ?? [])
        content.push({ type: "text", text: part });
      if (command.text) content.push({ type: "text", text: command.text });
      for (const attachment of command.attachments ?? []) {
        if (attachment.type === "image") {
          content.push({
            type: "image",
            source: {
              type: "base64",
              media_type: attachment.media_type,
              data: attachment.data,
            },
          });
        } else {
          const { name, path } = attachment;
          content.push({
            type: "text",
            text: `Read this Chat attachment snapshot: ${JSON.stringify({ name, path })}`,
          });
        }
      }
    }
    const uuid = randomUUID();
    current.submissions.set(uuid, {
      submissionId: command.submission_id,
      evidence: "none",
      steer: command.steer === true,
      queued: false,
    });
    current.unprocessedSubmissions += 1;
    current.inputQueue.push({
      type: "user",
      uuid,
      message: { role: "user", content },
      parent_tool_use_id: null,
      // `now` makes Claude Code abort the running tools and start this input.
      ...(command.steer && { priority: "now" as const }),
    });
    current.wakeInput?.();
  }

  function requestDecision(
    current: SessionState,
    toolName: string,
    input: Json,
    context: Parameters<CanUseTool>[2],
  ): Promise<PermissionResult> {
    return new Promise((resolve) => {
      if (current.ended || context.signal.aborted) {
        return resolve({ behavior: "deny", message: "Request cancelled" });
      }
      const requestId = `${current.generation}-${++requestCounter}`;
      const isQuestion = toolName === "AskUserQuestion";
      // Full access is turned on only by the person's pick of it, never by
      // remembering an answer: every session is started able to take it.
      const suggestions = context.suppressAlwaysAllowRule
        ? []
        : (context.suggestions ?? []).filter(
            (update) =>
              !(
                update.type === "setMode" && update.mode === "bypassPermissions"
              ),
          );
      current.requests.set(requestId, {
        isQuestion,
        input,
        suggestions,
        resolve,
      });
      context.signal.addEventListener(
        "abort",
        () => cancelRequest(current, requestId, "aborted"),
        { once: true },
      );
      if (isQuestion) {
        return emit({
          event: "question_request",
          generation: current.generation,
          request_id: requestId,
          tool_use_id: context.toolUseID,
          agent_id: context.agentID ?? null,
          questions: input.questions ?? [],
        });
      }
      emit({
        event: "permission_request",
        generation: current.generation,
        request_id: requestId,
        tool_name: toolName,
        tool_use_id: context.toolUseID,
        input,
        title: context.title ?? null,
        display_name: context.displayName ?? null,
        description: context.description ?? null,
        decision_reason: context.decisionReason ?? null,
        blocked_path: context.blockedPath ?? null,
        agent_id: context.agentID ?? null,
        default_to_no: context.defaultToNo ?? false,
        can_remember: suggestions.length > 0,
      });
    });
  }

  function cancelRequest(
    current: SessionState,
    requestId: string,
    reason: "aborted" | "interrupted" | "session_ended",
  ) {
    const pending = current.requests.get(requestId);
    if (!pending) return;
    current.requests.delete(requestId);
    emit({
      event: "request_cancelled",
      generation: current.generation,
      request_id: requestId,
      reason,
    });
    // Fail closed: a cancelled request never becomes an approval.
    pending.resolve({
      behavior: "deny",
      message: "Request cancelled",
      ...(reason === "interrupted" && { interrupt: true }),
    });
  }

  function respond(
    current: Session,
    command: Extract<Command, { cmd: "respond" }>,
  ) {
    const pending = current.requests.get(command.request_id);
    if (!pending) {
      return reject(command.id, "stale_request", "request is not pending");
    }
    const decision = command.decision;
    if (
      pending.isQuestion
        ? decision.kind === "allow"
        : decision.kind === "answer"
    ) {
      return reject(
        command.id,
        "invalid_command",
        pending.isQuestion
          ? "a question takes an answer or a denial"
          : "a permission request takes allow or deny",
      );
    }
    current.requests.delete(command.request_id);
    switch (decision.kind) {
      case "allow":
        pending.resolve({
          behavior: "allow",
          updatedInput: pending.input,
          ...(decision.remember &&
            pending.suggestions.length > 0 && {
              updatedPermissions: pending.suggestions,
            }),
        });
        break;
      case "answer":
        pending.resolve({
          behavior: "allow",
          updatedInput: {
            questions: pending.input.questions,
            // The SDK takes one string for each question; several answers are
            // comma-separated.
            answers: Object.fromEntries(
              Object.entries(decision.answers).map(([question, answer]) => [
                question,
                Array.isArray(answer) ? answer.join(", ") : answer,
              ]),
            ),
          },
        });
        break;
      case "deny":
        pending.resolve({
          behavior: "deny",
          message: decision.message ?? "The user denied this request",
        });
    }
    emit({
      event: "request_resolved",
      id: command.id,
      generation: current.generation,
      request_id: command.request_id,
      outcome: decision.kind,
    });
  }

  /**
   * Drops inputs Claude Code never started: they leave the unresolved set and the
   * host is told. An input that already started (it has `processing` evidence) is
   * not one: its cancel is the turn being aborted, not a refusal.
   */
  function rejectUnstarted(
    current: Session,
    uuids: string[],
    reason: "cancelled" | "discarded" | "refused",
  ): string[] {
    const rejected: string[] = [];
    for (const uuid of uuids) {
      const submission = current.submissions.get(uuid);
      if (!submission || submission.evidence === "processing") continue;
      current.submissions.delete(uuid);
      current.unprocessedSubmissions -= 1;
      const unread = current.inputQueue.findIndex((m) => m.uuid === uuid);
      if (unread >= 0) current.inputQueue.splice(unread, 1);
      rejected.push(submission.submissionId);
    }
    if (rejected.length > 0) {
      emit({
        event: "input_rejected",
        generation: current.generation,
        submission_ids: rejected,
        reason,
      });
    }
    return rejected;
  }

  /** How long Stop waits for Claude Code to take a steer it was just handed. */
  const QUEUED_WAIT_MS = 1000;

  /**
   * A steer handed to the SDK but not yet queued by Claude Code is in flight: an
   * interrupt that lands first would cancel nothing and the steer would start after
   * Stop. Wait (bounded) for its `queued` lifecycle frame so the interrupt can see it.
   */
  async function steersInFlight(current: Session) {
    const inFlight = () =>
      !current.ended &&
      [...current.submissions.values()].some(
        (s) => s.steer && s.evidence === "handed_to_sdk" && !s.queued,
      );
    if (!inFlight()) return;
    await new Promise<void>((resolve) => {
      const done = () => {
        if (inFlight()) return;
        current.queuedWaiters.delete(done);
        clearTimeout(timer);
        resolve();
      };
      const timer = setTimeout(() => {
        current.queuedWaiters.delete(done);
        resolve();
      }, QUEUED_WAIT_MS);
      current.queuedWaiters.add(done);
    });
  }

  async function interrupt(
    current: Session,
    command: Extract<Command, { cmd: "interrupt" }>,
  ) {
    // Stop wins over any answer still on its way from the host.
    for (const requestId of [...current.requests.keys()]) {
      cancelRequest(current, requestId, "interrupted");
    }
    const steers = (filter: (s: Submission) => boolean) =>
      [...current.submissions.entries()]
        .filter(([, s]) => s.steer && filter(s))
        .map(([uuid]) => uuid);
    // A steer the SDK has not read is ours to drop; Claude Code never sees it.
    const cancelled = rejectUnstarted(
      current,
      steers((s) => s.evidence === "none"),
      "cancelled",
    );
    try {
      await steersInFlight(current);
      // The session ended while Stop waited: nothing was interrupted, but the host
      // still gets an answer instead of waiting for one.
      const receipt = current.ended
        ? undefined
        : await current.query.interrupt(
            current.cancelQueuedOnInterrupt
              ? { cancelQueued: true }
              : undefined,
          );
      if (current.cancelQueuedOnInterrupt) {
        cancelled.push(
          ...rejectUnstarted(current, strings(receipt?.cancelled), "cancelled"),
        );
      } else if (current.query.cancelAsyncMessage) {
        // Older Claude Code: Stop leaves queued inputs alone, so cancel each one.
        for (const uuid of strings(receipt?.still_queued)) {
          if (await current.query.cancelAsyncMessage(uuid)) {
            cancelled.push(...rejectUnstarted(current, [uuid], "cancelled"));
          }
        }
      }
      emit({
        event: "interrupt_result",
        id: command.id,
        generation: current.generation,
        receipt: receipt !== undefined,
        still_queued_submission_ids: submissionIds(
          current,
          receipt?.still_queued,
        ),
        cancelled_submission_ids: cancelled,
      });
    } catch (error: unknown) {
      emit({
        event: "sdk_error",
        generation: current.generation,
        source: "interrupt",
        error: errorInfo(error),
      });
    }
  }

  async function stopTask(
    current: Session,
    command: Extract<Command, { cmd: "stop_task" }>,
  ) {
    const { query } = current;
    const answer = (outcome: "asked" | "refused", message: string | null) =>
      emit({
        event: "stop_task_result",
        id: command.id,
        generation: current.generation,
        task_id: command.task_id,
        outcome,
        message,
      });
    if (!query.stopTask) {
      return answer("refused", "this Claude Agent SDK cannot stop a task");
    }
    try {
      await query.stopTask(command.task_id);
      answer("asked", null);
    } catch (error) {
      answer("refused", errorInfo(error).message);
    }
  }

  async function taskOutput(
    current: Session,
    command: Extract<Command, { cmd: "task_output" }>,
  ) {
    const { query } = current;
    const answer = (
      result: {
        output: string;
        total_bytes: number;
        truncated: boolean;
      } | null,
      message: string | null,
    ) =>
      emit({
        event: "task_output_result",
        id: command.id,
        generation: current.generation,
        task_id: command.task_id,
        outcome: result ? "ok" : "refused",
        output: result?.output ?? "",
        total_bytes: result?.total_bytes ?? 0,
        truncated: result?.truncated ?? false,
        message,
      });
    if (!query.request) {
      return answer(null, "this Claude Agent SDK cannot read a task's output");
    }
    try {
      const { response } = await query.request({
        subtype: "get_task_output",
        task_id: command.task_id,
      });
      const body = isObject(response) ? response : {};
      const output = text(body.output);
      const total = number(body.total_bytes);
      if (output === null || total === null) {
        return answer(null, "Claude Code sent no output for this task");
      }
      answer(
        { output, total_bytes: total, truncated: body.truncated === true },
        null,
      );
    } catch (error) {
      answer(null, errorInfo(error).message);
    }
  }

  async function setSetting(
    current: Session,
    command: Extract<Command, { cmd: "set_setting" }>,
  ) {
    const { query } = current;
    const { setting } = command;
    const apply =
      setting.kind === "model"
        ? query.setModel?.bind(query, setting.value)
        : setting.kind === "effort"
          ? query.applyFlagSettings?.bind(query, {
              effortLevel: setting.value,
            })
          : query.setPermissionMode?.bind(query, setting.value);
    const answer = (outcome: "applied" | "refused", message: string | null) =>
      emit({
        event: "setting_result",
        id: command.id,
        generation: current.generation,
        outcome,
        message,
      });
    if (!apply) return answer("refused", "this SDK cannot change it");
    try {
      await apply();
      answer("applied", null);
    } catch (error) {
      answer("refused", errorInfo(error).message);
    }
  }

  /** Asks Claude Code how full the window is; nothing is said when it cannot tell. */
  function reportContextUsage(current: SessionState & { query?: SdkQuery }) {
    const ask = current.query?.getContextUsage?.bind(current.query);
    if (!ask) return;
    ask({ detail: "summary" }).then(
      (usage) => {
        if (current.ended || !isObject(usage)) return;
        const total = number(usage.totalTokens);
        const max = number(usage.maxTokens);
        if (total === null || max === null) return;
        emit({
          event: "context_usage",
          generation: current.generation,
          total_tokens: total,
          max_tokens: max,
          // Only what occupies the window: free space, the compaction reserve
          // and deferred tool schemas are not in use.
          categories: blocks(usage.categories)
            .filter((row) => row.kind === "used")
            .flatMap((row) => {
              const name = text(row.name);
              const tokens = number(row.tokens);
              return name && tokens ? [{ name, tokens }] : [];
            }),
          compacts_at:
            usage.isAutoCompactEnabled === true
              ? number(usage.autoCompactThreshold)
              : null,
        });
      },
      (error: unknown) =>
        deps.diagnostic(
          `reading context usage failed: ${errorInfo(error).message}`,
        ),
    );
  }

  const submissionIds = (current: Session, uuids: unknown) =>
    strings(uuids).flatMap(
      (uuid) => current.submissions.get(uuid)?.submissionId ?? [],
    );

  /** Reads SDK output independently of input and of pending human answers. */
  async function readOutput(current: Session) {
    try {
      for await (const message of current.query) {
        if (current.ended) return;
        try {
          translate(current, message);
        } catch (error) {
          deps.diagnostic(
            `could not translate an SDK message: ${String(error)}`,
          );
          unmapped(current, message);
        }
        const wait = deps.writable();
        if (wait) await wait;
      }
      endSession(current, "output_ended", null);
    } catch (error) {
      endSession(current, "sdk_error", errorInfo(error));
    }
  }

  function endSession(
    current: Session,
    reason: "closed" | "output_ended" | "sdk_error",
    error: ErrorInfo | null,
  ) {
    if (current.ended) return;
    current.ended = true;
    current.stop.abort();
    for (const requestId of [...current.requests.keys()]) {
      cancelRequest(current, requestId, "session_ended");
    }
    current.wakeInput?.();
    // A Stop waiting for a steer to queue has nothing left to wait for.
    for (const waiter of [...current.queuedWaiters]) waiter();
    try {
      current.query.close();
    } catch (cause) {
      deps.diagnostic(`closing the SDK query failed: ${String(cause)}`);
    }
    if (session === current) session = undefined;
    emit({
      event: "session_ended",
      generation: current.generation,
      reason,
      error,
      unresolved_inputs: [...current.submissions.values()].map((s) => ({
        submission_id: s.submissionId,
        evidence: s.evidence,
      })),
    });
  }

  function translate(current: Session, message: unknown) {
    if (!isObject(message)) return unmapped(current, message);
    const generation = current.generation;
    const parent = text(message.parent_tool_use_id);
    switch (message.type) {
      case "system":
        if (message.subtype === "compact_boundary") {
          emit({ event: "compacted", generation });
          return reportContextUsage(current);
        }
        if (message.subtype === "task_started")
          return taskStarted(current, message);
        if (
          message.subtype === "task_updated" ||
          message.subtype === "task_progress"
        )
          return taskUpdated(current, message);
        if (message.subtype === "task_notification")
          return taskEnded(current, message);
        if (message.subtype === "background_tasks_changed")
          return backgroundTasksSnapshot(current, message);
        if (message.subtype === "status") {
          // A status frame that names the inputs it is about echoes them as taken.
          noteProcessing(current, message);
          return unmapped(current, message);
        }
        if (message.subtype !== "init") return unmapped(current, message);
        current.cancelQueuedOnInterrupt = strings(
          message.capabilities,
        ).includes("interrupt_cancel_queued_v1");
        return emit({
          event: "session_info",
          generation,
          session_id: text(message.session_id),
          claude_code_version: text(message.claude_code_version),
          cwd: text(message.cwd),
          model: text(message.model),
          permission_mode: text(message.permissionMode),
          effort: text(message.effort),
          capabilities: strings(message.capabilities),
        });
      case "stream_event": {
        noteProcessing(current, message);
        const event = isObject(message.event) ? message.event : {};
        const delta = isObject(event.delta) ? event.delta : {};
        const index = number(event.index);
        const started = isObject(event.content_block)
          ? text(event.content_block.type)
          : null;
        if (
          event.type === "content_block_start" &&
          (started === "thinking" || started === "redacted_thinking")
        ) {
          if (index !== null) current.thinking.add(index);
          return emit({
            event: "thinking",
            generation,
            phase: "started",
            index,
            redacted: started === "redacted_thinking",
            at: Date.now(),
            parent_tool_use_id: parent,
          });
        }
        if (
          event.type === "content_block_stop" &&
          index !== null &&
          current.thinking.delete(index)
        ) {
          return emit({
            event: "thinking",
            generation,
            phase: "stopped",
            index,
            redacted: false,
            at: Date.now(),
            parent_tool_use_id: parent,
          });
        }
        if (event.type !== "content_block_delta") return;
        const body =
          delta.type === "text_delta"
            ? ({ kind: "text", text: text(delta.text) } as const)
            : delta.type === "thinking_delta"
              ? ({ kind: "thinking", text: text(delta.thinking) } as const)
              : null;
        // Other stream events are framing; assistant_content is authoritative.
        if (!body || body.text === null) return;
        return emit({
          event: "delta",
          generation,
          kind: body.kind,
          text: body.text,
          index: number(event.index),
          parent_tool_use_id: parent,
        });
      }
      case "assistant": {
        noteProcessing(current, message);
        const inner = isObject(message.message) ? message.message : {};
        for (const block of blocks(inner.content)) {
          const id = text(block.id);
          const name = text(block.name);
          if (block.type === "tool_use" && id !== null && name !== null)
            current.toolNames.set(id, name);
        }
        return emit({
          event: "assistant_content",
          generation,
          uuid: text(message.uuid),
          message_id: text(inner.id),
          parent_tool_use_id: parent,
          model: text(inner.model),
          blocks: blocks(inner.content).map(contentBlock),
          error: text(message.error),
          aborted: message.aborted === true,
        });
      }
      case "user": {
        // Echoed and replayed user input is already saved by the host; only tool
        // results carry new information.
        const inner = isObject(message.message) ? message.message : {};
        const outcome = isObject(message.tool_use_result)
          ? toolOutcome(message.tool_use_result)
          : null;
        for (const block of blocks(inner.content)) {
          if (block.type !== "tool_result") continue;
          const toolUseId = text(block.tool_use_id);
          if (
            toolUseId !== null &&
            (current.toolNames.get(toolUseId) !== "Monitor" ||
              (current.backgroundTasks.size === 0 &&
                current.foregroundTasks.size === 0))
          ) {
            current.toolNames.delete(toolUseId);
          }
          const parts = blocks(block.content);
          const pictureSession = text(message.session_id);
          const pictures = [];
          if (
            inner.role === "user" &&
            message.isReplay !== true &&
            block.is_error !== true &&
            toolUseId &&
            pictureSession
          ) {
            let remaining = MAX_PICTURE_PAYLOAD;
            for (const part of parts
              .filter((part) => part.type === "image")
              .slice(-MAX_RESULT_PICTURES)) {
              const source = part.source;
              const data = isObject(source) ? text(source.data) : null;
              if (
                !isObject(source) ||
                source.type !== "base64" ||
                source.media_type !== "image/png" ||
                !data ||
                data.length > remaining ||
                !/^[A-Za-z0-9+/]+={0,2}$/.test(data)
              ) {
                pictures.push(null);
              } else {
                pictures.push({ media_type: "image/png" as const, data });
                remaining -= data.length;
              }
            }
          }
          const full =
            text(block.content) ??
            parts
              .map(
                (part) =>
                  (part.type === "image" ? null : text(part.text)) ??
                  `[${text(part.type) ?? "content"}]`,
              )
              .join("\n");
          const result = {
            event: "tool_result",
            generation,
            tool_use_id: toolUseId,
            parent_tool_use_id: parent,
            uuid: parent === null ? text(message.uuid) : null,
            is_error: block.is_error === true,
            text: full.slice(-MAX_TOOL_RESULT_CHARS),
            truncated: full.length > MAX_TOOL_RESULT_CHARS,
            outcome,
          } as const;
          const preview = {
            ...result,
            ...(pictures.length && pictureSession
              ? { picture_session: pictureSession, pictures }
              : {}),
          };
          const oversized =
            pictures.length &&
            Buffer.byteLength(JSON.stringify(preview)) > MAX_PICTURE_FRAME;
          emit(
            oversized
              ? { ...preview, pictures: pictures.map(() => null) }
              : preview,
          );
        }
        return;
      }
      case "rate_limit_event": {
        const info = isObject(message.rate_limit_info)
          ? message.rate_limit_info
          : null;
        if (!info) return unmapped(current, message);
        const rawStatus = text(info.status);
        const status =
          rawStatus === "allowed" ||
          rawStatus === "allowed_warning" ||
          rawStatus === "rejected"
            ? rawStatus
            : null;
        const util = number(info.utilization);
        const resetsAt = number(info.resetsAt);
        return emit({
          event: "rate_limit",
          generation,
          status,
          rate_limit_type: text(info.rateLimitType),
          utilization: util !== null && Number.isFinite(util) ? util : null,
          resets_at:
            resetsAt !== null && Number.isFinite(resetsAt) ? resetsAt : null,
          is_using_overage:
            typeof info.isUsingOverage === "boolean"
              ? info.isUsingOverage
              : null,
        });
      }
      case "command_lifecycle":
        return commandLifecycle(current, message);
      case "result":
        return turnResult(current, message);
      default:
        return unmapped(current, message);
    }
  }

  /**
   * A task is a sub-agent when it is an agent-kind task a person would read: not a
   * shell or monitor, and not an ambient or transcript-less task. A frame with no task
   * type is taken for one only when it names a sub-agent type or carries the prompt it
   * was given, which a shell or monitor never does. Every other non-ambient task is a
   * background task; ambient and transcript-less ones stay unmapped, as do their
   * later frames.
   */
  function taskStarted(current: Session, message: Json) {
    const taskId = text(message.task_id);
    if (taskId === null) return unmapped(current, message);
    if (message.ambient === true || message.skip_transcript === true) {
      current.excludedTasks.add(taskId);
      return unmapped(current, message);
    }
    const kind = text(message.task_type);
    const agent =
      kind === "local_agent" ||
      (kind === null &&
        (text(message.subagent_type) !== null ||
          text(message.prompt) !== null));
    if (agent) return subAgentStarted(current, message, taskId);
    if (kind === "local_bash" && message.is_backgrounded === false) {
      current.foregroundTasks.set(taskId, message);
      return unmapped(current, message);
    }
    return backgroundTaskStarted(current, message, taskId, kind);
  }

  function taskUpdated(current: Session, message: Json) {
    const taskId = text(message.task_id);
    if (taskId !== null && current.subAgents.has(taskId))
      return subAgentUpdated(current, message);
    if (taskId !== null && current.foregroundTasks.has(taskId)) {
      const patch = isObject(message.patch) ? message.patch : {};
      if (patch.is_backgrounded !== true) return unmapped(current, message);
      // The task just moved to the background: it starts being one now.
      const start = current.foregroundTasks.get(taskId) ?? message;
      current.foregroundTasks.delete(taskId);
      backgroundTaskStarted(current, start, taskId, text(start.task_type));
    }
    if (taskId !== null && current.backgroundTasks.has(taskId))
      return backgroundTaskUpdated(current, message, taskId);
    return unmapped(current, message);
  }

  function taskEnded(current: Session, message: Json) {
    const taskId = text(message.task_id);
    if (taskId !== null && current.subAgents.has(taskId))
      return subAgentEnded(current, message);
    const status = text(message.status);
    if (taskId !== null && current.foregroundTasks.delete(taskId))
      return unmapped(current, message);
    if (
      taskId === null ||
      !current.backgroundTasks.has(taskId) ||
      message.ambient === true ||
      message.skip_transcript === true ||
      (status !== "completed" && status !== "failed" && status !== "stopped")
    ) {
      return unmapped(current, message);
    }
    // A run that sorts before the one being followed is late: its end must not remove the
    // task, or the current run's end would drop as unknown. Run ids sort in opening order.
    const ending = text(message.run_id);
    const following = current.backgroundTasks.get(taskId) ?? null;
    if (ending !== null && following !== null && ending < following)
      return unmapped(current, message);
    current.backgroundTasks.delete(taskId);
    return emit({
      event: "background_task_ended",
      generation: current.generation,
      task_id: taskId,
      run_id: text(message.run_id),
      tool_use_id: text(message.tool_use_id),
      status,
      reason: text(message.reason),
      summary: text(message.summary),
      output_file: text(message.output_file),
      // The SDK's typings carry no exit code; read one if a Claude Code version adds it.
      exit_code: number(message.exit_code),
    });
  }

  /**
   * The kind of a background task, from the SDK's `task_type` (a free string):
   *
   * | `task_type`                              | kind       |
   * | ---------------------------------------- | ---------- |
   * | `local_bash`, or contains `bash`/`shell` | `command`  |
   * | contains `monitor`                       | `monitor`  |
   * | `mcp_task`, or contains `mcp`            | `mcp_task` |
   * | `local_workflow`, contains `workflow`    | `workflow` |
   * | contains `daemon`                        | `daemon`   |
   * | anything else, or no type                | `other`    |
   *
   * `monitor` is tested before `mcp` so a Monitor over an MCP server stays a monitor.
   */
  function classifyTask(
    taskType: string | null,
    toolName: string | null = null,
  ): BackgroundTaskKind {
    // Claude Code runs a Monitor as a shell-typed task; only its tool_use says what it is.
    if (toolName === "Monitor") return "monitor";
    const type = taskType?.toLowerCase() ?? "";
    if (type.includes("monitor")) return "monitor";
    if (type.includes("bash") || type.includes("shell")) return "command";
    if (type.includes("mcp")) return "mcp_task";
    if (type.includes("workflow")) return "workflow";
    if (type.includes("daemon")) return "daemon";
    return "other";
  }

  /** Follow the newest run named for a task; a frame without a run changes nothing. */
  function rememberRun(current: Session, taskId: string, run: string | null) {
    const known = current.backgroundTasks.get(taskId) ?? null;
    if (
      !current.backgroundTasks.has(taskId) ||
      (run !== null && (known === null || run > known))
    )
      current.backgroundTasks.set(taskId, run ?? known);
  }

  const toolNameOf = (current: Session, toolUseId: unknown) => {
    const id = text(toolUseId);
    return id === null ? null : (current.toolNames.get(id) ?? null);
  };

  function backgroundTaskStarted(
    current: Session,
    message: Json,
    taskId: string,
    taskType: string | null,
  ) {
    rememberRun(current, taskId, text(message.run_id));
    return emit({
      event: "background_task_started",
      generation: current.generation,
      task_id: taskId,
      run_id: text(message.run_id),
      task_type: taskType,
      kind: classifyTask(taskType, toolNameOf(current, message.tool_use_id)),
      parent_task_id: text(message.parent_task_id),
      tool_use_id: text(message.tool_use_id),
      description: text(message.description),
      command: text(message.command),
    });
  }

  function backgroundTaskUpdated(
    current: Session,
    message: Json,
    taskId: string,
  ) {
    const patch = isObject(message.patch) ? message.patch : {};
    const usage = isObject(message.usage) ? message.usage : null;
    const total = usage ? number(usage.total_tokens) : null;
    return emit({
      event: "background_task_updated",
      generation: current.generation,
      task_id: taskId,
      run_id: text(message.run_id),
      description: text(patch.description) ?? text(message.description),
      summary: text(message.summary),
      tool_use_id: text(message.tool_use_id),
      background:
        typeof patch.is_backgrounded === "boolean"
          ? patch.is_backgrounded
          : null,
      usage:
        total !== null && usage
          ? {
              total_tokens: total,
              tool_uses: number(usage.tool_uses),
              duration_ms: number(usage.duration_ms),
            }
          : null,
    });
  }

  /** The level signal: agents and ambient tasks never appear in `running`. */
  function backgroundTasksSnapshot(current: Session, message: Json) {
    const entries = Array.isArray(message.tasks)
      ? message.tasks.filter(isObject)
      : [];
    const event = emit({
      event: "background_tasks_snapshot",
      generation: current.generation,
      running: entries.flatMap((entry) => {
        const taskId = text(entry.task_id);
        const taskType = text(entry.task_type);
        if (
          taskId === null ||
          entry.ambient === true ||
          entry.skip_transcript === true ||
          taskType === "local_agent" ||
          current.subAgents.has(taskId) ||
          current.excludedTasks.has(taskId)
        ) {
          return [];
        }
        // The SDK lists only live background tasks and its entries carry no
        // `is_backgrounded`: membership is what says a known foreground shell moved.
        const foreground = current.foregroundTasks.get(taskId);
        if (foreground !== undefined) {
          if (entry.is_backgrounded === false) return [];
          current.foregroundTasks.delete(taskId);
        } else if (
          taskType === "local_bash" &&
          entry.is_backgrounded === false
        ) {
          return [];
        }
        const toolUseId =
          text(entry.tool_use_id) ?? text(foreground?.tool_use_id);
        // A task first seen here is still ours to follow: later updates and its end
        // must map, not drop as unknown. A Monitor is a shell until its start names its
        // tool, so this may say `command`; that start corrects the kind downstream.
        rememberRun(current, taskId, text(entry.run_id));
        return [
          {
            task_id: taskId,
            run_id: text(entry.run_id),
            kind: classifyTask(taskType, toolNameOf(current, toolUseId)),
            parent_task_id: text(entry.parent_task_id),
            tool_use_id: toolUseId,
            description:
              text(entry.description) ?? text(foreground?.description),
            command: text(entry.command) ?? text(foreground?.command),
          },
        ];
      }),
    });
    return event;
  }

  function subAgentStarted(current: Session, message: Json, taskId: string) {
    const type = text(message.subagent_type);
    current.subAgents.add(taskId);
    const prompt = text(message.prompt);
    return emit({
      event: "sub_agent_started",
      generation: current.generation,
      task_id: taskId,
      run_id: text(message.run_id),
      tool_use_id: text(message.tool_use_id),
      parent_task_id: text(message.parent_task_id),
      description: text(message.description) ?? "",
      subagent_type: type,
      background: message.is_backgrounded === true,
      prompt:
        prompt === null ? null : prompt.slice(0, MAX_SUB_AGENT_PROMPT_CHARS),
      prompt_truncated: (prompt?.length ?? 0) > MAX_SUB_AGENT_PROMPT_CHARS,
      spawn_depth: number(message.spawn_depth),
    });
  }

  function subAgentUsage(value: unknown) {
    const total = isObject(value) ? number(value.total_tokens) : null;
    return total !== null && Number.isSafeInteger(total) && total >= 0
      ? { total_tokens: total }
      : null;
  }

  function subAgentUpdated(current: Session, message: Json) {
    const taskId = text(message.task_id);
    if (taskId === null || !current.subAgents.has(taskId)) {
      return unmapped(current, message);
    }
    const patch = isObject(message.patch) ? message.patch : {};
    const status = text(patch.status);
    return emit({
      event: "sub_agent_updated",
      generation: current.generation,
      task_id: taskId,
      run_id: text(message.run_id),
      status: SUB_AGENT_TASK_STATUSES.find((known) => known === status) ?? null,
      description: text(patch.description),
      background:
        typeof patch.is_backgrounded === "boolean"
          ? patch.is_backgrounded
          : null,
      error: text(patch.error),
      usage: subAgentUsage(message.usage),
    });
  }

  function subAgentEnded(current: Session, message: Json) {
    const taskId = text(message.task_id);
    const status = text(message.status);
    if (
      taskId === null ||
      !current.subAgents.has(taskId) ||
      (status !== "completed" && status !== "failed" && status !== "stopped")
    ) {
      return unmapped(current, message);
    }
    return emit({
      event: "sub_agent_ended",
      generation: current.generation,
      task_id: taskId,
      run_id: text(message.run_id),
      tool_use_id: text(message.tool_use_id),
      status,
      reason: text(message.reason),
      summary: text(message.summary) ?? "",
      usage: subAgentUsage(message.usage),
    });
  }

  const blocks = (content: unknown) =>
    Array.isArray(content) ? content.filter(isObject) : [];

  function contentBlock(block: Json): ContentBlock {
    if (block.type === "text" && typeof block.text === "string") {
      return { type: "text", text: block.text };
    }
    if (block.type === "thinking" && typeof block.thinking === "string") {
      return { type: "thinking", text: block.thinking };
    }
    if (
      block.type === "tool_use" &&
      typeof block.id === "string" &&
      typeof block.name === "string"
    ) {
      return {
        type: "tool_use",
        id: block.id,
        name: block.name,
        input: block.input,
      };
    }
    return { type: "other", block_type: text(block.type) };
  }

  /** Uuids of the user messages a frame says its turn has consumed. */
  const consumedUuids = (message: Json) =>
    Array.isArray(message.user_message_uuids)
      ? strings(message.user_message_uuids)
      : strings([message.user_message_uuid]);

  function noteProcessing(current: Session, message: Json) {
    if (current.unprocessedSubmissions === 0) return;
    const seen: string[] = [];
    for (const uuid of consumedUuids(message)) {
      const submission = current.submissions.get(uuid);
      if (!submission || submission.evidence === "processing") continue;
      submission.evidence = "processing";
      current.unprocessedSubmissions -= 1;
      seen.push(submission.submissionId);
    }
    if (seen.length > 0) {
      emit({
        event: "input_processing",
        generation: current.generation,
        submission_ids: seen,
      });
    }
  }

  /**
   * Claude Code's account of one input it was given. `started` proves the input is being
   * processed; `completed` alone proves nothing about delivery, and `queued` only that it
   * holds the input. An input dropped before it started is refused.
   */
  function commandLifecycle(current: Session, message: Json) {
    const uuid = text(message.command_uuid);
    const state = text(message.state);
    if (uuid === null) return unmapped(current, message);
    switch (state) {
      case "queued": {
        const submission = current.submissions.get(uuid);
        if (submission) submission.queued = true;
        for (const waiter of [...current.queuedWaiters]) waiter();
        return;
      }
      case "started":
        return noteProcessing(current, { user_message_uuid: uuid });
      case "completed":
        return;
      case "cancelled":
      case "discarded":
      case "refused":
        rejectUnstarted(current, [uuid], state);
        return;
      default:
        return unmapped(current, message);
    }
  }

  function turnResult(current: Session, message: Json) {
    const uuids = consumedUuids(message);
    const resolved: string[] = [];
    const unmatched: string[] = [];
    for (const uuid of uuids) {
      const submission = current.submissions.get(uuid);
      if (!submission) {
        unmatched.push(uuid);
        continue;
      }
      resolved.push(submission.submissionId);
      if (submission.evidence !== "processing") {
        current.unprocessedSubmissions -= 1;
      }
      current.submissions.delete(uuid);
    }
    emit({
      event: "turn_result",
      generation: current.generation,
      // Without uuids the result cannot be bound to an input, so none is resolved.
      correlation: uuids.length > 0 ? "uuid" : "none",
      submission_ids: resolved,
      unmatched_uuids: unmatched,
      pending_submission_ids: [...current.submissions.values()].map(
        (s) => s.submissionId,
      ),
      pending_steer_submission_ids: [...current.submissions.values()].flatMap(
        (s) => (s.steer ? [s.submissionId] : []),
      ),
      subtype: text(message.subtype),
      is_error: message.is_error === true,
      result_text: text(message.result),
      errors: strings(message.errors),
      stop_reason: text(message.stop_reason),
      terminal_reason: text(message.terminal_reason),
      denials: blocks(message.permission_denials).flatMap((denial) => {
        const tool = text(denial.tool_name);
        if (!tool) return [];
        const input = isObject(denial.tool_input) ? denial.tool_input : {};
        return [
          {
            tool_name: tool,
            command: text(input.command),
            // The file tools' path fields, as `sdk-tools.d.ts` names them.
            path:
              text(input.file_path) ??
              text(input.notebook_path) ??
              text(input.path),
          },
        ];
      }),
      queued_turn_count: number(message.queued_turn_count),
      num_turns: number(message.num_turns),
      duration_ms: number(message.duration_ms),
      session_id: text(message.session_id),
    });
    if (
      current.backgroundTasks.size === 0 &&
      current.foregroundTasks.size === 0
    ) {
      current.toolNames.clear();
    }
    reportContextUsage(current);
  }

  function boundedJsonStringify(
    value: unknown,
    limit: number,
  ): { json: string; truncated: boolean } {
    if (
      value === undefined ||
      typeof value === "function" ||
      typeof value === "symbol"
    ) {
      return { json: "null", truncated: false };
    }
    let out = "";
    let truncated = false;
    const seen = new Set<object>();

    const append = (chunk: string) => {
      if (truncated) return;
      if (out.length + chunk.length > limit) {
        out += chunk.slice(0, limit - out.length);
        truncated = true;
      } else {
        out += chunk;
      }
    };

    const appendString = (str: string) => {
      if (truncated) return;
      const remaining = limit - out.length;
      if (str.length > remaining) {
        const cut = remaining + 1;
        const last = str.charCodeAt(cut - 1);
        const prefix =
          last >= 0xd800 && last <= 0xdbff
            ? str.slice(0, cut + 1)
            : str.slice(0, cut);
        append(JSON.stringify(prefix));
        truncated = true;
      } else {
        append(JSON.stringify(str));
      }
    };

    const write = (current: unknown): void => {
      if (truncated) return;
      if (
        current !== null &&
        typeof current === "object" &&
        "toJSON" in current &&
        typeof (current as { toJSON?: unknown }).toJSON === "function"
      ) {
        current = (current as { toJSON: () => unknown }).toJSON();
      }
      if (isPicturePayload(current)) {
        appendString("[image]");
        return;
      }
      if (current === null) {
        append("null");
        return;
      }
      switch (typeof current) {
        case "string":
          appendString(current);
          return;
        case "number":
          append(Number.isFinite(current) ? String(current) : "null");
          return;
        case "boolean":
          append(current ? "true" : "false");
          return;
        case "object": {
          if (seen.has(current)) {
            appendString("[Circular]");
            return;
          }
          seen.add(current);
          try {
            if (Array.isArray(current)) {
              append("[");
              for (let i = 0; i < current.length && !truncated; i += 1) {
                if (i > 0) append(",");
                const item: unknown = current[i];
                if (
                  item === undefined ||
                  typeof item === "function" ||
                  typeof item === "symbol"
                ) {
                  append("null");
                } else {
                  write(item);
                }
              }
              append("]");
              return;
            }
            if (isObject(current)) {
              append("{");
              let first = true;
              for (const key of Object.keys(current)) {
                if (truncated) break;
                const entry = current[key];
                if (
                  entry === undefined ||
                  typeof entry === "function" ||
                  typeof entry === "symbol"
                ) {
                  continue;
                }
                if (!first) append(",");
                first = false;
                appendString(key);
                append(":");
                write(entry);
              }
              append("}");
              return;
            }
            append("null");
            return;
          } finally {
            seen.delete(current);
          }
        }
        default:
          append("null");
      }
    };

    write(value);
    return { json: out, truncated };
  }

  function unmapped(current: Session, message: unknown) {
    const { json, truncated } = boundedJsonStringify(
      message,
      MAX_UNMAPPED_JSON_CHARS,
    );
    emit({
      event: "sdk_message_unmapped",
      generation: current.generation,
      sdk_type: isObject(message) ? text(message.type) : null,
      sdk_subtype: isObject(message) ? text(message.subtype) : null,
      json,
      truncated,
    });
  }

  return {
    handleLine,
    /** The host closed stdin or is going away: release the SDK session. */
    shutdown() {
      if (pendingFork) pendingFork.cancelled = true;
      if (session) endSession(session, "closed", null);
      probes.forEach((close) => close());
    },
  };
}
