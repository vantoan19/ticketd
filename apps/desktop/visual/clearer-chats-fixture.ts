import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import {
  ChatError,
  chatSnapshotSchema,
  type ChatClient,
  type LinkedRecord,
  type SubAgent,
  type TranscriptItem,
} from "@/features/chats/client";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";

declare global {
  interface Window {
    clearerChats: {
      openSourceChatTitle: string;
      failNextBranch?: boolean;
      openedPath?: string;
    };
    unknownCommands: string[];
  }
}

const FIXED_MS = Date.parse("2026-11-28T16:00:00Z");
const iso = (offsetSec: number) =>
  new Date(FIXED_MS + offsetSec * 1000).toISOString();

const claudeCaps: SubAgent["capabilities"] = {
  brief: true,
  text: true,
  reasoning: true,
  model: true,
  end: true,
  stop: true,
  resume: true,
  direct_message: true,
};

const ticketPrimary: LinkedRecord = {
  kind: "ticket",
  id: "t-kq29",
  reference: "T-KQ29",
  title: "Enforce per-key rate limits",
  status: "In progress",
};

const ticketSecondary: LinkedRecord = {
  kind: "ticket",
  id: "t-kq30",
  reference: "T-KQ30",
  title: "Add Retry-After header tests",
  status: "Todo",
};

const subAgents: SubAgent[] = [
  {
    id: "sa-prev-ok",
    native_id: "toolu_prev_ok",
    title: "Map mounted API routes",
    type: "Explore",
    model: "Claude Haiku 5.5",
    status: "completed",
    started_at: iso(-520),
    ended_at: iso(-470),
    runs: 1,
    steps_count: 5,
    files_changed: 1,
    result:
      "Listed 18 mounted routes under /v1 and /v2. Every mutating route enters middleware/auth.ts.",
    capabilities: claudeCaps,
    brief: {
      source: "main_agent",
      text: "Inventory every Express route and note which ones bypass auth or rate-limit middleware.",
    },
  },
  {
    id: "sa-prev-fail",
    native_id: "toolu_prev_fail",
    title: "Replay burst fixture",
    type: "Bash",
    model: "Claude Haiku 5.5",
    status: "failed",
    started_at: iso(-510),
    ended_at: iso(-460),
    runs: 1,
    steps_count: 2,
    files_changed: 0,
    detail: "Redis fixture socket closed before burst completed.",
    capabilities: claudeCaps,
    brief: {
      source: "main_agent",
      text: "Run the burst load fixture against the local Redis limiter.",
    },
  },
  {
    id: "sa-working",
    native_id: "toolu_work",
    title: "Check limiter bypasses",
    type: "Explore",
    model: "Claude Haiku 5.5",
    status: "running",
    started_at: iso(-95),
    runs: 1,
    steps_count: 3,
    files_changed: 0,
    current_step: "Reading src/api/limiter.ts",
    capabilities: claudeCaps,
    brief: {
      source: "main_agent",
      text: "Find every way a request could bypass the limiter: missing keys, header casing, retries, or routes mounted early.",
    },
    linked_tickets: [
      {
        id: "t-kq29",
        reference: "T-KQ29",
        title: "Enforce per-key rate limits",
        status: "In progress",
        trashed: false,
      },
      {
        id: "t-kq31",
        reference: "T-KQ31",
        title: "Legacy header fallback",
        status: "Canceled",
        trashed: true,
      },
    ],
  },
  {
    id: "sa-waiting",
    native_id: "toolu_wait",
    title: "Patch retry jitter",
    type: "general-purpose",
    model: "Claude Sonnet 5.5",
    status: "running",
    started_at: iso(-80),
    runs: 1,
    steps_count: 4,
    files_changed: 1,
    current_step: "Waiting to run integration tests",
    capabilities: claudeCaps,
    brief: {
      source: "main_agent",
      text: "Add bounded jitter to Retry-After handling and verify the limiter integration suite stays deterministic.",
    },
    linked_tickets: [
      {
        id: "t-kq30",
        reference: "T-KQ30",
        title: "Add Retry-After header tests",
        status: "Todo",
        trashed: false,
      },
    ],
  },
  {
    id: "sa-finished",
    native_id: "toolu_done",
    title: "Audit webhook routes",
    type: "Explore",
    model: "Claude Haiku 5.5",
    status: "completed",
    started_at: iso(-120),
    ended_at: iso(-42),
    runs: 1,
    steps_count: 6,
    files_changed: 2,
    result:
      "All 14 webhook routes enforce signature verification before touching the limiter. Two legacy health endpoints stay exempt by design.",
    capabilities: claudeCaps,
    brief: {
      source: "main_agent",
      text: "Verify every webhook route enforces HMAC verification and rate limiting. Report exempted endpoints separately.",
    },
    linked_tickets: [
      {
        id: "t-kq29",
        reference: "T-KQ29",
        title: "Enforce per-key rate limits",
        status: "In progress",
        trashed: false,
      },
      {
        id: "t-kq31",
        reference: "T-KQ31",
        title: "Legacy header fallback",
        status: "Canceled",
        trashed: true,
      },
    ],
  },
  {
    id: "sa-failed",
    native_id: "toolu_fail",
    title: "Run load soak check",
    type: "Bash",
    model: "Claude Haiku 5.5",
    status: "failed",
    started_at: iso(-115),
    ended_at: iso(-35),
    runs: 1,
    steps_count: 3,
    files_changed: 0,
    detail: "Timed out waiting for integration fixture.",
    capabilities: claudeCaps,
    brief: {
      source: "main_agent",
      text: "Execute the 30-second soak script and report p99 latency under throttling.",
    },
  },
];

const mainItems: TranscriptItem[] = [
  // Finished earlier turn (folds into `<Harness> · Worked for … · N steps · M sub-agents · 1 failed ›`).
  {
    id: "m-t1",
    turn_id: "turn-1",
    at: iso(-540),
    kind: "turn",
    started_at: iso(-540),
    ended_at: iso(-420),
    outcome: "completed",
  },
  {
    id: "m-u1",
    turn_id: "turn-1",
    at: iso(-540),
    kind: "user",
    text: "Audit the API rate limiter before we tighten defaults.",
    delivery: "delivered",
  },
  {
    id: "m-s1",
    turn_id: "turn-1",
    at: iso(-535),
    kind: "steps",
    steps: [
      {
        kind: "read",
        target: "src/api/rate-limit.ts",
        targets: [{ text: "src/api/rate-limit.ts" }],
        state: "done",
      },
      {
        kind: "search",
        target: "applyLimiter",
        targets: [{ text: "applyLimiter" }],
        state: "done",
      },
    ],
  },
  {
    id: "m-sa-prev-ok",
    turn_id: "turn-1",
    at: iso(-520),
    kind: "sub_agent",
    sub_agent: "sa-prev-ok",
    run: 1,
    status: "completed",
    started_at: iso(-520),
    ended_at: iso(-470),
  },
  {
    id: "m-sa-prev-fail",
    turn_id: "turn-1",
    at: iso(-510),
    kind: "sub_agent",
    sub_agent: "sa-prev-fail",
    run: 1,
    status: "failed",
    started_at: iso(-510),
    ended_at: iso(-460),
    detail: "Redis fixture socket closed before burst completed.",
  },
  {
    id: "m-r1",
    turn_id: "turn-1",
    at: iso(-420),
    kind: "response",
    text: "I mapped the mounted API routes and isolated the burst failure to the fixture socket. Ready to check bypasses and patch retry jitter.",
    state: "complete",
  },
  // Live turn with 4 sub-agents in one white-paper bordered group + pending sub-agent approval.
  {
    id: "m-t2",
    turn_id: "turn-2",
    at: iso(-130),
    kind: "turn",
    started_at: iso(-130),
    outcome: "active",
  },
  {
    id: "m-u2",
    turn_id: "turn-2",
    at: iso(-130),
    kind: "user",
    text: "Check for bypasses, audit webhooks, patch retry jitter, and re-run the soak test.",
    delivery: "delivered",
  },
  {
    id: "m-plan",
    turn_id: "turn-2",
    at: iso(-126),
    kind: "plan",
    state: "running",
    steps: [
      { text: "Audit webhook signatures", status: "completed" },
      { text: "Verify bypass paths and jitter", status: "in_progress" },
      { text: "Re-run burst and soak tests", status: "pending" },
    ],
  },
  {
    id: "m-sa-work",
    turn_id: "turn-2",
    at: iso(-95),
    kind: "sub_agent",
    sub_agent: "sa-working",
    run: 1,
    status: "running",
    started_at: iso(-95),
  },
  {
    id: "m-sa-wait",
    turn_id: "turn-2",
    at: iso(-80),
    kind: "sub_agent",
    sub_agent: "sa-waiting",
    run: 1,
    status: "running",
    started_at: iso(-80),
  },
  {
    id: "m-sa-done",
    turn_id: "turn-2",
    at: iso(-120),
    kind: "sub_agent",
    sub_agent: "sa-finished",
    run: 1,
    status: "completed",
    started_at: iso(-120),
    ended_at: iso(-42),
  },
  {
    id: "m-sa-fail",
    turn_id: "turn-2",
    at: iso(-115),
    kind: "sub_agent",
    sub_agent: "sa-failed",
    run: 1,
    status: "failed",
    started_at: iso(-115),
    ended_at: iso(-35),
    detail: "Timed out waiting for integration fixture.",
  },
  // Sub-agent owned items for finished, working, and failed pages.
  {
    id: "sa-fin-s1",
    turn_id: "sa-fin-t1",
    owner: "sa-finished",
    at: iso(-110),
    kind: "steps",
    steps: [
      {
        kind: "read",
        target: "src/api/webhooks.ts",
        targets: [{ text: "src/api/webhooks.ts" }],
        state: "done",
      },
      {
        kind: "edit",
        target: "src/api/webhooks.test.ts",
        targets: [{ text: "src/api/webhooks.test.ts" }],
        state: "done",
        added_lines: 18,
        removed_lines: 4,
      },
    ],
  },
  {
    id: "sa-fin-note",
    turn_id: "sa-fin-t1",
    owner: "sa-finished",
    at: iso(-75),
    kind: "response",
    text: "Checking the signature guard before the limiter runs on each webhook route.",
    state: "complete",
  },
  {
    id: "sa-fin-result",
    turn_id: "sa-fin-t1",
    owner: "sa-finished",
    at: iso(-42),
    kind: "response",
    text: "All 14 webhook routes enforce signature verification before touching the limiter. Two legacy health endpoints stay exempt by design.",
    state: "complete",
  },
  {
    id: "sa-fail-s1",
    turn_id: "sa-fail-t1",
    owner: "sa-failed",
    at: iso(-105),
    kind: "steps",
    steps: [
      {
        kind: "run",
        target: "npm run soak:limiter",
        command: "npm run soak:limiter",
        state: "failed",
        exit_code: 124,
      },
    ],
  },
  {
    id: "sa-fail-marker",
    turn_id: "sa-fail-t1",
    owner: "sa-failed",
    at: iso(-35),
    kind: "marker",
    reason: "failed",
    message: "Timed out waiting for integration fixture.",
  },
  {
    id: "sa-wait-req",
    turn_id: "turn-2",
    owner: "sa-waiting",
    at: iso(-25),
    kind: "request",
    request: "approval",
    state: "pending",
    title: "wants to run integration tests",
    subject: "npm test -- rate-limit.integration",
    reason: "Needs local test database access",
    free_text: false,
    options: [
      { id: "allow-once", label: "Allow once" },
      { id: "allow-session", label: "Allow for session" },
      { id: "deny", label: "Deny" },
    ],
  },
];

const mainChat: MockChat = {
  updated_at: iso(-25),
  chat: chatState({
    id: "main-subagents",
    title: "Rate limit middleware",
    harness: { id: "claude-code", name: "Claude Code" },
    activity: "waiting",
    doing: { label: "Running sub-agents", since: iso(-130) },
    links: [ticketPrimary, ticketSecondary],
    sub_agents: subAgents,
    editable_message_ids: ["m-u1"],
    context: {
      used: 164_000,
      window: 200_000,
      categories: [
        { name: "Messages", tokens: 124_000 },
        { name: "Files", tokens: 40_000 },
      ],
      at: FIXED_MS - 30_000,
    },
    settings: {
      model: {
        current: "claude-sonnet-4-5",
        changeable: true,
        applies_from: "next_turn",
        options: [
          {
            id: "claude-sonnet-4-5",
            label: "Sonnet 4.5",
            is_default: true,
            allowed: true,
          },
          {
            id: "claude-opus-4-5",
            label: "Opus 4.5",
            is_default: false,
            allowed: true,
          },
        ],
      },
      effort: {
        current: "high",
        changeable: true,
        applies_from: "next_turn",
        options: [
          { id: "medium", label: "Medium", is_default: false, allowed: true },
          { id: "high", label: "High", is_default: true, allowed: true },
        ],
      },
      permission: {
        current: "ask",
        changeable: true,
        applies_from: "next_turn",
        options: [
          {
            id: "ask",
            label: "Ask before editing",
            permission: "ask",
            is_default: true,
            allowed: true,
          },
        ],
      },
    },
    background_tasks: [
      {
        id: "bt-1",
        native_id: "shell-1",
        kind: "command",
        state: "running",
        title: "Watch Redis latency",
        command: "redis-cli --latency-history",
        started_at: iso(-110),
        stoppable: true,
        output_available: true,
        output_source: "rpc",
      },
    ],
  }),
  items: mainItems,
};

const usageLimitChat: MockChat = {
  updated_at: iso(-180),
  chat: chatState({
    id: "usage-limit",
    title: "Quota pause check",
    harness: { id: "codex", name: "Codex" },
    activity: "failed",
    problem: {
      kind: "usage_limit",
      past: true,
      resets_at: Math.floor(FIXED_MS / 1000) + 7200,
    },
    links: [ticketPrimary],
  }),
  items: [
    {
      id: "ul-u1",
      turn_id: "ul-t1",
      at: iso(-240),
      kind: "user",
      text: "Verify the Retry-After parser handles HTTP-date values.",
      delivery: "delivered",
    },
    {
      id: "ul-m1",
      turn_id: "ul-t1",
      at: iso(-180),
      kind: "marker",
      reason: "failed",
      message: "You reached your usage limit.",
    },
  ],
};

const branchSourceChat: MockChat = {
  updated_at: iso(-600),
  chat: chatState({
    id: "branch-source",
    title: "Payment retries",
    harness: { id: "codex", name: "Codex" },
    editable_message_ids: ["br-u1", "br-u2"],
    links: [ticketPrimary],
  }),
  items: [
    {
      id: "br-t1",
      turn_id: "br-turn-1",
      at: iso(-900),
      kind: "turn",
      started_at: iso(-900),
      ended_at: iso(-860),
      outcome: "completed",
    },
    {
      id: "br-u1",
      turn_id: "br-turn-1",
      at: iso(-900),
      kind: "user",
      text: "Summarize the payment retry loop.",
      delivery: "delivered",
    },
    {
      id: "br-r1",
      turn_id: "br-turn-1",
      at: iso(-860),
      kind: "response",
      text: "Retries run up to 3 times with fixed backoff of 2s.",
      state: "complete",
    },
    {
      id: "br-t2",
      turn_id: "br-turn-2",
      at: iso(-720),
      kind: "turn",
      started_at: iso(-720),
      ended_at: iso(-600),
      outcome: "completed",
    },
    {
      id: "br-u2",
      turn_id: "br-turn-2",
      at: iso(-720),
      kind: "user",
      text: "Switch retries to exponential backoff capped at 30s.",
      delivery: "delivered",
    },
    {
      id: "br-r2",
      turn_id: "br-turn-2",
      at: iso(-600),
      kind: "response",
      text: "Updated the backoff schedule and kept idempotency keys intact.",
      state: "complete",
    },
  ],
};

const branchedChat: MockChat = {
  updated_at: iso(-300),
  chat: chatState({
    id: "branched-chat",
    title: "Payment retries (jitter)",
    harness: { id: "codex", name: "Codex" },
    links: [ticketPrimary],
    continued_from: {
      chat_id: "branch-source",
      title: "Payment retries",
      message_id: "br-u2",
      retention: "active",
      available: true,
    },
  }),
  items: [
    {
      id: "bc-u1",
      turn_id: "bc-t1",
      at: iso(-300),
      kind: "user",
      text: "Use exponential backoff with full jitter instead of fixed delays.",
      delivery: "delivered",
      note: {
        kind: "branched_files_changed",
        sub_agents: [],
        background_tasks: [],
        text: "Note from ticketd: This Chat continues from an earlier message in another Chat. Files in the working folder may have changed since then.",
      },
    },
    {
      id: "bc-r1",
      turn_id: "bc-t1",
      at: iso(-260),
      kind: "response",
      text: "Applied full jitter capped at 30s in src/stall.ts:50 and added deterministic seed tests. [Retry trace](/tmp/retries.txt)",
      state: "complete",
    },
    {
      id: "bc-f1",
      turn_id: "bc-t1",
      at: iso(-259),
      kind: "files",
      state: "ended",
      files: [
        {
          path: "src/stall.ts",
          open_path: "src/stall.ts",
          kind: "modified",
          confirmed: true,
          added_lines: 1,
          removed_lines: 1,
        },
      ],
    },
  ],
};

const seedChats = [mainChat, usageLimitChat, branchSourceChat, branchedChat];
for (const seed of seedChats) {
  const checked = chatSnapshotSchema.safeParse({
    chat: seed.chat,
    items: seed.items,
    cursor: 0,
  });
  if (!checked.success) {
    throw new Error(
      `Invalid clearer-chats fixture ${seed.chat.id}: ${JSON.stringify(checked.error.issues)}`,
    );
  }
}

const baseClient = createMockChatClient({
  chats: seedChats,
  records: [ticketPrimary, ticketSecondary],
});
export const chatClient: ChatClient = {
  ...baseClient,
  async turnChanges(chat, tool, scope) {
    if (chat !== "branched-chat")
      return baseClient.turnChanges(chat, tool, scope);
    const path = "src/stall.ts";
    const selected = scope ?? "turn:bc-f1";
    return {
      files: [
        {
          path,
          paths: [path],
          from: null,
          incomplete: false,
          changed_again: selected === "turn:earlier",
          diffs: [
            {
              path,
              binary: false,
              hunks: [
                {
                  old_start: 49,
                  old_count: 2,
                  new_start: 49,
                  new_count: 2,
                  lines: [
                    {
                      kind: "context",
                      text: "// Set a hard limit on checkout retries.",
                    },
                    {
                      kind: "remove",
                      text: "export const checkoutDeadline = 2000;",
                    },
                    {
                      kind: "add",
                      text: "export const checkoutDeadline = 30000;",
                    },
                  ],
                },
              ],
            },
          ],
        },
      ],
      choices: [
        { id: "turn:bc-f1", label: "Last Turn" },
        { id: "turn:earlier", label: "Turn 1" },
        { id: "chat", label: "Whole Chat" },
        { id: "uncommitted", label: "Not committed" },
        { id: "branch", label: "Branch · main" },
      ],
      selected,
      commands: [],
      incomplete: false,
    };
  },
  async hasLocalFile(_, path) {
    if (path === "/tmp/retries.txt") return "ask";
    return path === "src/stall.ts";
  },
  async previewClickedFile(_, path) {
    window.clearerChats.openedPath = path;
    if (path !== "/tmp/retries.txt")
      throw new ChatError("gone", "File missing");
    return { kind: "text", text: "Retry succeeded after 30 seconds." };
  },
  async previewLocalFile(_, path) {
    if (path !== "src/stall.ts") throw new ChatError("gone", "File missing");
    const lines = Array.from({ length: 60 }, (_, index) =>
      index === 49
        ? "export const checkoutDeadline = 30000;"
        : `export const delay${index + 1} = ${100 * (index + 1)};`,
    );
    return { kind: "text", text: lines.join("\n") };
  },
  async branchFromMessage(...args) {
    if (window.clearerChats.failNextBranch) {
      window.clearerChats.failNextBranch = false;
      throw new ChatError("failed", "The folder is locked by another process.");
    }
    if (!baseClient.branchFromMessage) {
      throw new Error("Mock chat client does not implement branchFromMessage");
    }
    return baseClient.branchFromMessage(...args);
  },
};

window.clearerChats = {
  openSourceChatTitle: branchSourceChat.chat.title,
};

mockWindows("main");
mockIPC(
  (command, payload) => {
    switch (command) {
      case "find_ticket_rows":
        return [];
      case "find_tickets_with_updates":
        return (payload as { projection?: string } | undefined)?.projection
          ? { items: [], omitted: false }
          : [];
      case "take_plugin_folder_request":
        return null;
      case "workspace_change_token":
        return 0;
      case "draft_cutover_pending":
        return false;
      case "draft_retentions":
      case "document_tags":
        return [];
      case "find_tickets":
      case "list_plans":
        return [];
      case "plugin:window|inner_size":
        return {
          width: window.innerWidth * window.devicePixelRatio,
          height: window.innerHeight * window.devicePixelRatio,
        };
      case "plugin:window|scale_factor":
        return window.devicePixelRatio;
      case "plugin:window|is_decorated":
        return true;
      case "plugin:window|is_maximized":
      case "plugin:window|is_fullscreen":
        return false;
      case "plugin:notification|register_listener":
      case "plugin:notification|registerListener":
        return 1;
      case "plugin:window|set_title":
      case "plugin:window|set_background_color":
      case "plugin:window|set_theme":
      case "plugin:webview|set_webview_background_color":
      case "report_webview_error":
        return null;
      case "updates_state":
        return {
          revision: 0,
          automatic: false,
          dismissed: false,
          install_on_quit: false,
          status: "unavailable",
        };
      default:
        return bridgeDefault(command);
    }
  },
  { shouldMockEvents: true },
);

window.unknownCommands = unknownCommands;
