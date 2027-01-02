import type { ChatSummary } from "@/features/chats/client";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { chatState, type MockChat } from "@/features/chats/mock-client";
import type { ChatClient, TranscriptItem } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { handoverChoicesSchema } from "@/features/chats/handover/commands";
import type { HandoverParty } from "@/features/chats/handover/party";
import {
  handoverStateSchema,
  type HandoverState,
} from "@/features/chats/handover/state";
import { pickHandover } from "@/features/chats/handover/use-handover";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import * as story from "./handover-story";

declare global {
  interface Window {
    unknownCommands: string[];
    sceneReady: boolean;
  }
}

const { CHAT, HARNESS, at, party } = story;
const CONTINUE = "Continue from where you stopped.";

interface Scene {
  work?: story.Work;
  /** Picked and not sent. */
  pick?: {
    to?: () => HandoverParty;
    words?: string;
    notes?: string[];
    signedOut?: boolean;
    over?: number;
  };
  /** Sent and waiting. */
  waiting?: Partial<HandoverState>;
  /** Older queued messages, which the handoff holds. */
  held?: boolean;
  question?: boolean;
  /** Accepted: the next one is at work, or has answered. */
  took?: "working" | "answered";
  guest?: boolean;
  queued?: string[];
  /** The next one's effort is known, and shown. */
  effort?: boolean;
  /** A Chat without an Agent: only its Harness can change. */
  plain?: boolean;
  /** Why Builder's work was cut short, on the card over the message box. */
  problem?: "usage_limit" | "failed";
  /** A restart is planned for when the limit resets. */
  restart?: boolean;
  /** A handoff nobody could confirm, and the person stopped waiting. */
  aside?: boolean;
  /** Messages written for Builder, left after the handoff. */
  onHold?: boolean;
  /** Security Expert answered Builder after the handoff. */
  reply?: boolean;
  /** One Harness can never take this Chat. */
  never?: boolean;
  /** Switched to Claude Code before, and with `back` to Codex again. */
  switched?: "once" | "back";
}

const work = (
  id: string,
  kind: HandoverState["outstanding"][number]["kind"],
  title: string,
  extra = {},
) => ({ id, kind, title, stoppable: true, stopping: false, ...extra });
const command = work("bank", "background_task", "npm run bank:fake");
const checker = work("refunds", "sub_agent", "Check the refund path");
const turn = work("turn", "turn", "The current turn");

const ran = (outstanding: HandoverState["outstanding"]): Scene => ({
  work: "finished",
  waiting: { running: false, outstanding },
});

const review = (
  why: NonNullable<HandoverState["waits"]>["why"],
  how: Scene["work"] = "finished",
  extra: Partial<HandoverState> = {},
  sentence?: string,
): Scene => ({
  work: how,
  waiting: {
    phase: "review",
    running: false,
    outstanding: [],
    waits: { why, sentence },
    ...extra,
  },
});

const idle = (pick: Scene["pick"] = {}): Scene => ({
  work: "finished",
  pick,
});

const claude = () => party("builder", HARNESS.claude);
const plainClaude = () => party(null, HARNESS.claude);

const SCENES: Record<string, Scene> = {
  quiet: {},
  "quiet-limit": { work: "failed", problem: "usage_limit" },
  "quiet-restart": {
    work: "failed",
    problem: "usage_limit",
    restart: true,
  },
  "quiet-error": { work: "failed", problem: "failed" },
  "quiet-plain": { plain: true },
  "quiet-task": { never: true },
  "picked-other": {
    pick: { to: claude, words: "Now cover the retry after a refund." },
  },
  "picked-cross": { pick: { to: () => party("security") } },
  "picked-restart": {
    work: "failed",
    restart: true,
    pick: { to: claude, words: CONTINUE },
  },
  "picked-plain": {
    plain: true,
    pick: { to: plainClaude, words: "Now cover the retry after a refund." },
  },
  "picked-back": {
    work: "failed",
    switched: "once",
    pick: { to: () => party("builder", HARNESS.codex), words: CONTINUE },
  },
  "queued-switch": { waiting: { to: claude(), message: CONTINUE } },
  "took-switch": { work: "finished", switched: "once" },
  "took-plain": { work: "finished", switched: "once", plain: true },
  "took-back": { work: "finished", switched: "back" },
  picked: { pick: {}, effort: true },
  "picked-idle": idle(),
  "picked-home": {
    pick: {
      words: [
        "Please review the checkout cutover for October before we publish the release guidance. Compare the two regional rollout checklists and flag any step whose operator, deadline, or rollback owner is still ambiguous.",
        "Give special attention to the checkout-cache fallback. Verify that the migration can restart safely after a network interruption, name the last known good release, and propose a short update for Support.",
        "Report the three highest-impact gaps, the evidence required to clear each one, and a final recommendation for the Thursday change window.",
      ].join("\n\n"),
      notes: [
        `This stays Builder's Home Chat. ${party("reviewer").agent?.name} gets none of Builder's Home defaults or memory.`,
      ],
    },
  },
  "picked-out": idle(),
  "picked-words": { pick: { words: "Also log the bank’s answer." } },
  "picked-switch": {
    work: "failed",
    pick: { to: () => party("builder", HARNESS.claude), words: CONTINUE },
  },
  "picked-signin": idle({ to: () => party("security"), signedOut: true }),
  "picked-long": idle({ over: 1240 }),
  "picked-guest": { guest: true, pick: {} },
  "picked-task": { pick: { notes: ["The result still goes to Planner."] } },
  "picked-answered": idle({
    notes: ["Planner has the answer. New ones stay here."],
  }),
  queued: { waiting: {} },
  "queued-effort": { waiting: {}, effort: true },
  "queued-more": {
    waiting: {
      would_stop: {
        turn: true,
        sub_agents: 1,
        background_tasks: 2,
        advice: 0,
        stay_running: 0,
      },
    },
  },
  "queued-question": { question: true, waiting: {} },
  "queued-held": { held: true, waiting: {} },
  "queued-two": {
    queued: ["Then look at the refund path."],
    waiting: { behind: ["b0"] },
  },
  halting: {
    waiting: { timing: "stop", outstanding: [{ ...turn, stopping: true }] },
  },
  "runs-on": ran([command]),
  "runs-many": ran([command, checker]),
  "runs-service": ran([
    work("linear", "service_change", "Linear", { stoppable: false }),
  ]),
  // One Harness that cannot stop a single thing, so the button says what goes.
  "runs-all": {
    work: "finished",
    waiting: {
      ...ran([
        { ...command, stoppable: false },
        { ...checker, stoppable: false },
      ]).waiting,
      from: party("builder", HARNESS.agy),
    },
  },
  "cant-tell": ran([
    work("tests", "program", "npm test", { stoppable: false }),
  ]),
  "you-stopped": review("stopped", "stopped"),
  "stopped-early": review("failed", "failed"),
  "at-limit": review("limit", "failed", { to: party("security") }),
  "at-limit-same": review("limit", "failed"),
  reopened: review("reopened"),
  "needs-you": review("sign_in", "finished", { to: party("security") }),
  "folder-moved": review("folder"),
  "task-gone": review(
    "gone",
    "finished",
    {},
    "Planner took this task back. This message won’t be sent",
  ),
  "did-not-start": review(
    "refused",
    "finished",
    {},
    "Reviewer didn’t start. Nothing was sent",
  ),
  starts: {
    work: "finished",
    effort: true,
    waiting: { phase: "starting", running: false, outstanding: [] },
  },
  "no-answer": {
    work: "finished",
    waiting: { phase: "unknown", running: false, outstanding: [] },
  },
  aside: { work: "finished", aside: true },
  "took-held": { work: "finished", took: "answered", onHold: true },
  "took-reply": { work: "finished", took: "answered", reply: true },
  took: { work: "finished", took: "working" },
  "took-answered": { work: "finished", took: "answered" },
};

const query = new URLSearchParams(location.search);
const name = query.get("scene") ?? "quiet";
/** Another Chat is in view, so this one is only a row of the list. */
const away = query.has("away");
const scene = SCENES[name];
if (!scene) throw new Error("No scene " + name);

const how = scene.work ?? "running";
const running = how === "running";
/** The Harness the Chat is on now. */
const on =
  scene.waiting?.from?.harness ??
  (scene.switched === "once" ? HARNESS.claude : HARNESS.codex);
const builder = party(scene.plain ? null : "builder", on);
const next = scene.waiting?.to ?? scene.pick?.to?.() ?? party("reviewer");
const to = scene.effort ? { ...next, effort: "medium" } : next;
const taken = scene.took ? party("reviewer") : builder;
const guest = scene.guest ? story.choice("security") : null;
const profiles = story.AGENTS.map((agent) =>
  agent.id === guest?.id
    ? { ...agent, runs_with: { ...agent.runs_with, harness: on.id } }
    : agent,
);
const behind = (scene.queued ?? []).map((text, n) => ({ id: "b" + n, text }));
const held = scene.held
  ? [
      { id: "q1", text: "Publish the branch." },
      { id: "q2", text: "Then update the payment rules." },
    ]
  : [];

const conversation = story.items(how).map((item) =>
  scene.guest && item.kind === "user" && item.id === "m2"
    ? {
        ...item,
        text: "Could a retry charge twice if the bank drops its reply?",
      }
    : item,
);
if (scene.question)
  conversation.push({
    kind: "request",
    id: "ask",
    at: at(10, 41),
    request: "question",
    title: "Should a second try wait for the bank first?",
    options: [
      { id: "y", label: "Yes, up to ten seconds" },
      { id: "n", label: "No, try at once" },
    ],
    free_text: true,
    state: "pending",
  } as TranscriptItem);

/** A switch made earlier, and what the Harness it went to answered. */
function switchedTurn(
  n: number,
  from: HandoverParty,
  to: HandoverParty,
  when: string,
  ended: string,
  reply: string,
) {
  const model = story.MODEL[to.harness.id];
  return [
    {
      kind: "handover",
      id: "handover:s" + n,
      at: when,
      handover_id: "s" + n,
      from,
      to,
      parts: scene!.plain || scene!.pick ? 7 : 8,
    },
    {
      kind: "user",
      id: "m" + n,
      at: when,
      text: CONTINUE,
      delivery: "delivered",
    },
    {
      kind: "turn",
      id: "t" + n,
      at: when,
      turn_id: "turn-" + n,
      started_at: when,
      harness: to.harness,
      model,
      ended_at: ended,
      outcome: "completed",
    },
    {
      kind: "steps",
      id: "s" + n,
      turn_id: "turn-" + n,
      at: when,
      steps: [{ kind: "read", target: "src/payments/retry.ts", state: "done" }],
    },
    {
      kind: "response",
      id: "r" + n,
      turn_id: "turn-" + n,
      at: ended,
      text: reply,
      state: "complete",
    },
  ] as TranscriptItem[];
}
if (scene.switched) {
  const side = (harness: (typeof HARNESS)["codex" | "claude"]) =>
    party(scene.plain ? null : "builder", harness);
  conversation.push(
    ...switchedTurn(
      3,
      side(HARNESS.codex),
      side(HARNESS.claude),
      at(10, 48),
      at(10, 52),
      "I read the change and ran the tests again: 14 of 14 pass. Next I’ll cover the retry after a refund.",
    ),
  );
  if (scene.switched === "back")
    conversation.push(
      ...switchedTurn(
        4,
        side(HARNESS.claude),
        side(HARNESS.codex),
        at(11, 4),
        at(11, 9),
        "The refund case is covered now: 15 of 15 pass. The payment rules still need one line about it.",
      ),
    );
}

if (scene.aside)
  conversation.push({
    kind: "user",
    id: "m3",
    at: at(10, 48),
    text: story.DRAFT,
    delivery: "set_aside",
    handoff: { to: party("reviewer"), set_aside: true },
  });

const handoffId = "h1";
if (scene.took) {
  const answered = scene.took === "answered";
  const ran = { harness: HARNESS.codex, model: "GPT-5.5 Codex" };
  conversation.push(
    ...([
      {
        kind: "handover",
        id: "handover:h1",
        at: at(10, 48),
        handover_id: handoffId,
        from: builder,
        to: party("reviewer"),
        parts: 8,
      },
      {
        kind: "user",
        id: "m3",
        at: at(10, 48),
        text: story.DRAFT,
        delivery: "delivered",
      },
      {
        kind: "turn",
        id: "t3",
        at: at(10, 48),
        turn_id: "turn-3",
        started_at: at(10, 48),
        ...ran,
        ...(answered
          ? { ended_at: at(10, 52), outcome: "completed" }
          : { outcome: "active" }),
      },
      ...(answered
        ? [
            {
              kind: "steps",
              id: "s3",
              turn_id: "turn-3",
              at: at(10, 49),
              steps: [
                {
                  kind: "read",
                  target: "src/payments/retry.ts",
                  state: "done",
                },
              ],
            },
            {
              kind: "response",
              id: "r3",
              turn_id: "turn-3",
              at: at(10, 52),
              text: "I found one way to charge twice: after a refund, the bank forgets the old key, so a retry pays again. Nothing else in the change can.\n\nI changed nothing.",
              state: "complete",
            },
          ]
        : [
            {
              kind: "steps",
              id: "s3",
              turn_id: "turn-3",
              at: at(10, 48),
              steps: [
                {
                  kind: "read",
                  target: "src/payments/retry.ts",
                  state: "running",
                  started_at: at(10, 48),
                },
              ],
            },
          ]),
    ] as TranscriptItem[]),
  );
}

const working = scene.took === "working" || (running && !scene.took);
const now = at(10, 46);
const main: MockChat = {
  updated_at: at(10, 44),
  items: conversation,
  chat: chatState({
    id: CHAT,
    title: "Payment retries",
    harness: on,
    folder: {
      path: "/Users/alex/Projects/Mori",
      name: "Mori",
      branch: { kind: "branch", name: "fix/checkout-retries" },
    },
    links: story.LINKS as never,
    // Starting the next one counts as work, with no turn of anyone's yet.
    activity: scene.problem
      ? "failed"
      : working || scene.waiting?.phase === "starting"
        ? "working"
        : scene.question
          ? "waiting"
          : "idle",
    turn_running: working,
    unseen: away && scene.took === "answered",
    ...(scene.took && { agent_name: "Reviewer" }),
    ...(guest && { agent_name: "Builder" }),
    ...(scene.onHold && {
      held: [
        { id: "q1", text: "Publish the branch." },
        { id: "q2", text: "Then update the payment rules." },
      ].map((one) => ({
        ...one,
        editing: false,
        to: builder,
        kind: "message" as const,
      })),
    }),
    ...(scene.reply && {
      waiting_replies: [
        {
          advice_id: "reply",
          adviser_name: "Security Expert",
          asked_by: "Builder",
          standing: {
            kind: "withheld" as const,
            reason: "Reviewer may not ask Security Expert.",
          },
        },
      ],
    }),
    settings: story.settingsOf(on) as never,
    ...(scene.problem && {
      problem: {
        kind: scene.problem,
        past: true,
        ...(scene.problem === "usage_limit"
          ? { resets_at: Date.parse(at(14, 0)) / 1000 }
          : {
              message:
                "It closed in the middle of the turn. Edits already made are kept.",
            }),
      },
    }),
    ...(scene.restart && { continue_at: at(14, 0) }),
    queue: [...held, ...behind],
    queue_paused: Boolean(scene.waiting),
    ...(scene.waiting && {
      handover: handoverStateSchema.parse({
        id: handoffId,
        phase: "waiting",
        timing: "after_turn",
        from: builder,
        to,
        running,
        outstanding: running ? [turn] : [],
        message: query.has("fileOnly") ? "" : story.DRAFT,
        files: query.has("fileOnly")
          ? [
              {
                id: "file",
                name: "payment_settlement_verification_export.json",
                media_type: "application/json",
              },
            ]
          : [],
        behind: [],
        would_stop: {
          turn: true,
          sub_agents: 0,
          background_tasks: 0,
          advice: 0,
          stay_running: 0,
        },
        since: now,
        ...scene.waiting,
      }),
    }),
  }),
};

const mock = story.client(
  main,
  scene.waiting?.waits?.why === "sign_in" ? to.harness.id : undefined,
);
const from = taken;
const pick = scene.pick;

mock.agents = async (id) =>
  id !== CHAT || scene.plain
    ? { choices: [], inputs: [], answering: null }
    : {
        choices: story.AGENTS.map((one) => story.choice(one.id)),
        inputs: [
          { message_id: "m1", agent_id: "builder", agent_name: "Builder" },
          {
            message_id: "m2",
            agent_id: guest?.id ?? "builder",
            agent_name: guest?.name ?? "Builder",
          },
          ...(scene.switched ? ["m3", "m4"] : []).map((message_id) => ({
            message_id,
            agent_id: "builder",
            agent_name: "Builder",
          })),
          ...(scene.took
            ? [
                {
                  message_id: "m3",
                  agent_id: "reviewer",
                  agent_name: "Reviewer",
                },
              ]
            : []),
        ],
        elsewhere: [],
        answering: story.choice(scene.took ? "reviewer" : "builder"),
        skipped: [],
        follows: null,
        followed_by: [],
      };
mock.previewContext = async () => [];

// The list says what the bridge will: a handoff that waits for the person needs
// them, and one that is under way counts as work.
const needsYou =
  Boolean(scene.waiting?.waits) ||
  scene.waiting?.phase === "unknown" ||
  name === "cant-tell";
const listed = <T extends ChatSummary>(rows: T[]): T[] =>
  rows.map((row) => {
    if (row.id !== CHAT || !scene.waiting) return row;
    // A question the Harness asks outranks the handoff, as in the host.
    if (row.status.word === "Question") return row;
    const word = !needsYou
      ? "Working"
      : scene.waiting.phase === "unknown"
        ? "Not confirmed"
        : "Handoff is waiting";
    return {
      ...row,
      activity: needsYou ? "waiting" : "working",
      needs_you: needsYou,
      handoff_waits: needsYou,
      status: {
        rank: needsYou ? "question" : "working",
        unseen: false,
        word,
        label: word,
        detail: null,
      },
    };
  });
const listChats = mock.listChats.bind(mock);
mock.listChats = async (...args) => listed(await listChats(...args));
const listAttention = mock.listAttentionChats?.bind(mock);
if (listAttention)
  mock.listAttentionChats = async () => {
    const { active, archived } = await listAttention();
    return { active: listed(active), archived };
  };
// A scene is set up without sending, so Edit is answered here.
mock.takeBackHandover = async () => {
  mock.patch(CHAT, { handover: undefined, queue_paused: false });
  return {
    to: { agent_id: "reviewer" },
    text: story.DRAFT,
    attachments: [],
    left_out: [],
    edits: [],
  };
};
mock.gitStatus = async () => ({
  is_git_repo: true,
  branch: "fix/checkout-retries",
  detached: false,
  ahead: 0,
  behind: 0,
  dirty_count: 3,
  staged_count: 0,
  dirty_added: 68,
  dirty_removed: 10,
  pr_url: null,
});
mock.handoverChoices = async () =>
  handoverChoicesSchema.parse({
    from,
    agents: (scene.plain ? [] : ["reviewer", "security", "writer"]).map(
      (id) => ({ to: party(id, id === guest?.id ? on : undefined), notes: [] }),
    ),
    harnesses: [HARNESS.claude, HARNESS.codex, HARNESS.agy]
      .filter((harness) => harness.id !== from.harness.id)
      .map((harness) => ({
        to: {
          ...party(null, harness),
          ...(from.agent && { agent: from.agent }),
        },
        ...(scene.never &&
          harness.id === HARNESS.agy.id && {
            blocker: {
              code: "harness",
              sentence: "Only for Chats you drive",
            },
          }),
        notes: [],
        permissions: [],
      })),
    queued: 0,
    running,
    timings: ["now"],
  });
mock.previewHandover = async (input) => {
  const target =
    input.to.agent_id && !input.to.harness ? party(input.to.agent_id) : to;
  // Codex has worked in this Chat before, and starts fresh all the same.
  const all = story.excerpts(running, how === "stopped" || how === "failed");
  const removed = input.edits
    .filter((each) => each.action === "remove")
    .map((each) => each.id);
  const sent = all.filter((one) => !removed.includes(one.id));
  return story.preview({
    to: target,
    sections: [
      ...sent,
      ...story.RECORDS.map((record) => ({
        id: "record:" + record.id,
        group: "record",
        kind: record.kind,
        title: record.title,
        body: "",
        caution: false,
        changed: false,
        removable: true,
        editable: false,
      })),
      ...story.always(target),
    ],
    left_out: [
      ...all
        .filter((one) => removed.includes(one.id))
        .map((section) => ({ section, why: "removed" })),
      { section: story.earlier, why: "earlier" },
    ],
    more_left_out: false,
    room: { limit: 1, used: 1, over: pick?.over ?? 0 },
    over: pick?.over ?? 0,
    returning: scene.switched === "once",
    notes: pick?.notes ?? [],
    ...(pick?.signedOut && {
      needs: {
        kind: "not_signed_in",
        title: `${target.harness.name} is signed out`,
        blocks_send: true,
      },
    }),
    access: story.access(),
  });
};
mock.handoverSent = async () => ({
  access: story.access(),
  sections: [
    ...story.excerpts(false, false).map((one) => ({
      id: one.id,
      label: one.title,
      text: one.body,
      source:
        one.kind === "result" || one.kind === "effect"
          ? `Recorded ${clock(one.at!)}`
          : `${one.author ?? "You"}, ${clock(one.at!)}`,
    })),
    {
      id: "records",
      label: "Linked records",
      text: "T-CK42, Safer checkout, Payment rules",
    },
    ...story.always(party("reviewer")).map((one) => ({
      id: one.id,
      label: one.title,
      text: one.body,
    })),
  ],
});

function clock(time: string) {
  return new Date(time).toLocaleTimeString("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
  });
}

if (pick) {
  const draft = draftOf(mock as ChatClient, CHAT);
  pickHandover(mock, CHAT, to, builder);
  draft.setText(pick.words ?? story.DRAFT, []);
}

export const chatClient: ChatClient = mock;

mockWindows("main");
mockIPC(
  (command, payload) => {
    switch (command) {
      case "agent_list":
        return profiles;
      case "agent_chats":
        return scene.plain
          ? []
          : [
              {
                agent_id: from.agent!.id,
                name: from.agent!.name,
                harness: on.id,
                chat_ids: [CHAT],
                responsible_for: [CHAT],
              },
            ];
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
