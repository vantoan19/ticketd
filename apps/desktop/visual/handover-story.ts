// The sample story of a handoff: Builder's work in a small shop, handed to Reviewer.
// Invented for the pictures; nothing here is a real record.
import {
  createMockChatClient,
  chatState,
  HARNESS_OPTIONS,
  type MockChat,
} from "@/features/chats/mock-client";
import type { TranscriptItem } from "@/features/chats/client";
import { handoverPreviewSchema } from "@/features/chats/handover/commands";
import type { HandoverParty } from "@/features/chats/handover/party";

export const CHAT = "c1";
export const DRAFT =
  "Check this for duplicate charges. Report only, don’t change anything.";

export const at = (hour: number, minute: number) => {
  const time = new Date();
  time.setHours(hour, minute, 0, 0);
  return time.toISOString();
};

export const HARNESS = {
  codex: { id: "codex", name: "Codex" },
  claude: { id: "claude-code", name: "Claude Code" },
  agy: { id: "antigravity", name: "Antigravity" },
};
type Harness = (typeof HARNESS)[keyof typeof HARNESS];

export const MODEL: Record<string, string> = {
  codex: "GPT-5.5 Codex",
  "claude-code": "Opus 5.5",
  antigravity: "Gemini 3.5 Pro",
};
const ASKS: Record<string, { id: string; label: string }> = {
  codex: { id: "own", label: "Codex settings" },
  "claude-code": { id: "default", label: "Ask before edits" },
  antigravity: { id: "default", label: "Ask for approval" },
};

const agent = (
  id: string,
  name: string,
  avatar: string,
  description: string,
  harness: string,
) => ({
  id,
  name,
  handle: id,
  handle_ambiguous: false,
  avatar,
  description,
  instructions: "",
  preferences: "",
  runs_with: { harness, model: null },
  advisers: [],
});
export const AGENTS = [
  agent("builder", "Builder", "fox", "Writes and tests code", "codex"),
  agent(
    "reviewer",
    new URLSearchParams(location.search).get("reviewer") ?? "Reviewer",
    "owl",
    "Reads changes and reports problems",
    "codex",
  ),
  agent(
    "security",
    "Security Expert",
    "cat",
    "Looks for ways in",
    "claude-code",
  ),
  agent("writer", "Writer", "whale", "Writes for customers", "claude-code"),
];
export const choice = (id: string) => {
  const found = AGENTS.find((one) => one.id === id)!;
  return { id, name: found.name, handle: found.handle };
};

export function party(id: string | null, harness?: Harness): HandoverParty {
  const found = AGENTS.find((one) => one.id === id);
  const runs =
    harness ??
    Object.values(HARNESS).find((one) => one.id === found!.runs_with.harness)!;
  return {
    ...(found && { agent: { id: found.id, name: found.name } }),
    harness: runs,
    model: MODEL[runs.id],
    permission: ASKS[runs.id],
  };
}

const option = (id: string, label: string, extra = {}) => ({
  id,
  label,
  is_default: false,
  allowed: true,
  ...extra,
});
export const OPTIONS = [
  ...HARNESS_OPTIONS,
  {
    harness_id: "antigravity",
    models: [
      {
        ...option("gemini-3.5-pro", "Gemini 3.5 Pro", { is_default: true }),
        efforts: [],
      },
    ],
    permission: {
      options: [option("default", "Ask for approval", { is_default: true })],
      changeable: true,
      applies_from: "next_turn" as const,
    },
  },
];

export function settingsOf(harness: Harness) {
  const offered = OPTIONS.find((one) => one.harness_id === harness.id)!;
  const model =
    offered.models.find((one) => one.is_default) ?? offered.models[0]!;
  const setting = (options: typeof offered.models, current: string) => ({
    current,
    options: options.map((one) =>
      one.id === "default" ? { ...one, id: "opus", label: "Opus 5.5" } : one,
    ),
    changeable: true,
    applies_from: "next_turn" as const,
  });
  const permission = offered.permission!;
  return {
    model: setting(offered.models, model.id === "default" ? "opus" : model.id),
    ...(model.efforts.length && {
      effort: {
        ...setting(
          model.efforts as never,
          model.efforts.find((one) => one.is_default)?.id ?? "medium",
        ),
      },
    }),
    permission: {
      ...permission,
      current: (
        permission.options.find(
          (one) => "permission" in one && one.permission === "ask",
        ) ?? permission.options[0]!
      ).id,
      changeable: true,
      applies_from: "next_turn" as const,
    },
  };
}

const REQUEST =
  "Make the payment retry safe. If the bank’s reply gets lost, a second try must never charge the customer twice. Keep the order page as it is.";
const CORRECTION =
  "Don’t publish the branch yet. Cover a lost reply with a test first.";
const FIRST =
  "The first payment’s key is now saved with the order, and every retry sends that same key. The bank then answers with the first receipt instead of charging again.\n\nI left the order page alone.";
const ANSWER =
  "The new test drops the bank’s reply and pays again: **one order, one charge**. All 14 tests pass.\n\nOne gap: a retry after a **refund** isn’t covered. The bank may treat the old key as used.";

const step = (kind: string, target: string, over = {}) => ({
  kind,
  target,
  state: "done",
  ...over,
});
const changed = (
  path: string,
  added: number,
  removed: number,
  kind = "modified",
) => ({
  path,
  open_path: "/Users/alex/Projects/Mori/" + path,
  kind,
  added_lines: added,
  removed_lines: removed,
  confirmed: true,
});
const CODEX_TURN = { harness: HARNESS.codex, model: "GPT-5.5 Codex" };
const turn = (n: number, from: string, over: object) => ({
  kind: "turn",
  id: `t${n}`,
  at: from,
  turn_id: `turn-${n}`,
  started_at: from,
  ...over,
});
const lostReply = () => [
  step("create", "test/payments/lost-reply.test.ts", { added_lines: 41 }),
  step("edit", "src/payments/bank.ts", { added_lines: 3, removed_lines: 1 }),
];
const opening = () => [
  {
    kind: "user",
    id: "m1",
    at: at(10, 21),
    text: REQUEST,
    delivery: "delivered",
  },
  turn(1, at(10, 21), {
    ...CODEX_TURN,
    ended_at: at(10, 33),
    outcome: "completed",
  }),
  {
    kind: "steps",
    id: "s1",
    at: at(10, 22),
    steps: [
      step("read", "src/payments/retry.ts"),
      step("read", "src/payments/bank.ts"),
      step("search", "paymentKey"),
      step("edit", "src/payments/retry.ts", {
        added_lines: 24,
        removed_lines: 9,
      }),
      step("edit", "src/orders/order.ts", {
        added_lines: 6,
        removed_lines: 0,
      }),
      step("run", "npm test", {
        command: "npm test",
        exit_code: 0,
        duration_ms: 21000,
      }),
    ],
  },
  {
    kind: "response",
    id: "r1",
    at: at(10, 33),
    text: FIRST,
    state: "complete",
  },
  {
    kind: "user",
    id: "m2",
    at: at(10, 36),
    text: CORRECTION,
    delivery: "delivered",
  },
];
const interim = () => ({
  kind: "response",
  id: "r2a",
  at: at(10, 37),
  text: "I’ll make the test bank drop its reply, then pay a second time.",
  state: "complete",
});

export type Work = "running" | "finished" | "stopped" | "failed";

export function items(work: Work): TranscriptItem[] {
  const rest = {
    running: () => [
      turn(2, at(10, 36), { ...CODEX_TURN, outcome: "active" }),
      interim(),
      {
        kind: "steps",
        id: "s2",
        at: at(10, 38),
        steps: [
          ...lostReply(),
          step("run", "npm test", {
            command: "npm test",
            state: "running",
            started_at: new Date(Date.now() - 38000).toISOString(),
          }),
        ],
      },
    ],
    finished: () => [
      turn(2, at(10, 36), {
        ...CODEX_TURN,
        ended_at: at(10, 44),
        outcome: "completed",
      }),
      {
        kind: "steps",
        id: "s2",
        at: at(10, 38),
        steps: [
          ...lostReply(),
          step("run", "npm test", {
            command: "npm test",
            exit_code: 0,
            duration_ms: 24000,
          }),
        ],
      },
      {
        kind: "response",
        id: "r2",
        at: at(10, 44),
        text: ANSWER,
        state: "complete",
      },
      {
        kind: "files",
        id: "f2",
        at: at(10, 44),
        turn_id: "turn-2",
        state: "ended",
        files: [
          changed("src/payments/retry.ts", 24, 9),
          changed("src/payments/bank.ts", 3, 1),
          changed("test/payments/lost-reply.test.ts", 41, 0, "added"),
        ],
      },
    ],
    stopped: () => [
      turn(2, at(10, 36), {
        ...CODEX_TURN,
        ended_at: at(10, 41),
        outcome: "stopped",
      }),
      interim(),
      {
        kind: "steps",
        id: "s2",
        at: at(10, 38),
        steps: [
          ...lostReply(),
          step("run", "npm test", {
            command: "npm test",
            state: "not_finished",
          }),
        ],
      },
      { kind: "marker", id: "x2", at: at(10, 41), reason: "stopped" },
    ],
    failed: () => [
      turn(2, at(10, 36), {
        ...CODEX_TURN,
        ended_at: at(10, 41),
        outcome: "failed",
      }),
      interim(),
      {
        kind: "steps",
        id: "s2",
        at: at(10, 38),
        steps: [
          ...lostReply(),
          step("run", "npm test", {
            command: "npm test",
            state: "not_finished",
          }),
        ],
      },
    ],
  }[work];
  return [...opening(), ...rest()] as TranscriptItem[];
}

/** What went with the message, as the popover and the sent list show it. */
export function excerpts(live: boolean, stopped: boolean) {
  const answer = live
    ? ["answer", "Builder’s answer", "Added when this turn ends", null]
    : stopped
      ? [
          "part",
          "Unfinished",
          "Builder added a test for the lost reply. The test run started, and no result was recorded. Run it again before relying on it.",
          "result",
        ]
      : [
          "answer",
          "Builder’s answer",
          "The new test drops the bank’s reply and pays again: one order, one charge. All 14 tests pass. One gap: a retry after a refund isn’t covered. The bank may treat the old key as used.",
          "answer",
        ];
  const section = (
    id: string,
    title: string,
    body: string,
    kind: string,
    time: string | null,
    author: string | null,
    caution = false,
  ) => ({
    id,
    group: "chat" as const,
    kind,
    title,
    body,
    at: time,
    author,
    caution,
    changed: false,
    removable: true,
    editable: true,
    source: { message: "m1" },
  });
  return [
    section("goal", "Your request", REQUEST, "request", at(10, 21), null),
    section(
      "latest",
      "Your last message",
      CORRECTION,
      "request",
      at(10, 36),
      null,
    ),
    section(
      answer[0]!,
      answer[1]!,
      answer[2]!,
      answer[3] ?? "answer",
      live ? null : stopped ? at(10, 41) : at(10, 44),
      live ? null : "Builder",
      stopped,
    ),
    ...(live || stopped
      ? []
      : [
          section(
            "tests",
            "Tests",
            "npm test: 14 of 14 passed.",
            "result",
            at(10, 43),
            null,
          ),
          section(
            "open",
            "Not confirmed",
            "Builder’s comment on MORI-214 in Linear was sent, but Linear never answered. Check whether it is there before writing it again.",
            "effect",
            at(10, 42),
            null,
            true,
          ),
        ]),
  ];
}

export const earlier = {
  id: "first",
  group: "chat" as const,
  kind: "answer",
  title: "Builder’s answer",
  body: "The first payment’s key is now saved with the order, and every retry sends that same key.",
  at: at(10, 33),
  author: "Builder",
  caution: false,
  changed: false,
  removable: true,
  editable: true,
  source: { message: "m1" },
};

export const RECORDS = [
  {
    kind: "ticket" as const,
    id: "ticket-42",
    reference: "T-CK42",
    title: "Test payment retries after a lost connection",
  },
  {
    kind: "plan" as const,
    id: "plan-checkout",
    reference: null,
    title: "Safer checkout",
  },
  {
    kind: "document" as const,
    id: "doc-signin",
    reference: null,
    title: "Payment rules",
  },
];
export const LINKS = [
  {
    kind: "ticket",
    id: "ticket-42",
    reference: "T-CK42",
    title: "Test payment retries after a lost connection",
    status: "In progress",
  },
  { kind: "document", id: "doc-signin", title: "Payment rules" },
];

const ROLE: Record<string, string> = {
  reviewer:
    "Reads changes and reports problems. Name the file and the line, and say what goes wrong. Don’t edit unless asked.",
  security:
    "Looks for ways in. Say how someone would do it, and how bad it would be.",
};

export function always(to: HandoverParty) {
  const section = (id: string, title: string, body: string) => ({
    id,
    group: "always" as const,
    kind: id,
    title,
    body,
    caution: false,
    changed: false,
    removable: false,
    editable: false,
  });
  return [
    ...(to.agent && ROLE[to.agent.id]
      ? [section("role", `${to.agent.name}’s instructions`, ROLE[to.agent.id]!)]
      : []),
    section(
      "guide",
      "Workflow guide",
      "Write a test for every fix. Ask before you publish a branch.",
    ),
  ];
}

export function access() {
  const service = (connector: string, name: string, kind: "ask" | "block") => ({
    connector,
    name,
    state: "ready" as const,
    choices: { read: kind, send: kind, change: kind, delete: kind },
  });
  return {
    folder: {
      path: "/Users/alex/Projects/Mori",
      worktree: null,
      available: true,
    },
    records: RECORDS,
    terminals: [
      { id: "term", title: "dev server", shell_name: "zsh", running: true },
    ],
    services: [
      service("linear", "Linear", "ask"),
      service("stripe", "Stripe", "block"),
    ],
    unknown: [],
  };
}

export const preview = handoverPreviewSchema.parse.bind(handoverPreviewSchema);

const other = (
  id: string,
  title: string,
  harness: Harness,
  hour: number,
  text: string,
): MockChat => ({
  chat: chatState({
    id,
    title,
    harness,
    folder: { path: "/Users/alex/Projects/Mori", name: "Mori" },
    activity: "idle",
  }),
  updated_at: at(hour, 5),
  items: [
    {
      kind: "user",
      id: id + "u",
      at: at(hour, 0),
      text: title,
      delivery: "delivered",
    },
    {
      kind: "response",
      id: id + "r",
      at: at(hour, 5),
      text,
      state: "complete",
    },
  ],
});

export function client(main: MockChat, signedOut?: string) {
  return createMockChatClient({
    now: new Date().toISOString(),
    options: OPTIONS,
    harnesses: [
      { id: "claude-code", name: "Claude Code" },
      { id: "codex", name: "Codex" },
      { id: "antigravity", name: "Antigravity" },
    ].map((harness) => ({
      ...harness,
      status: harness.id === signedOut ? "not_signed_in" : "ready",
    })),
    chats: [
      main,
      other(
        "c2",
        "Checkout review",
        HARNESS.claude,
        9,
        "The waiting screen keeps the order visible.",
      ),
      other("c3", "Verify the build", HARNESS.codex, 8, "All tests passed."),
      other(
        "c4",
        "Preview print sizes",
        HARNESS.claude,
        8,
        "Both sizes are available.",
      ),
      other(
        "c5",
        "Review the returns policy",
        HARNESS.codex,
        7,
        "The policy is consistent.",
      ),
    ],
  });
}
