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
    guest?: boolean;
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

const SCENES: Record<string, Scene> = {
  quiet: {},
  picked: { pick: {}, effort: true },
  "picked-idle": idle(),
  "picked-out": idle(),
  "picked-words": { pick: { words: "Also log the bank’s answer." } },
  "picked-switch": {
    work: "failed",
    pick: { to: () => party("builder", HARNESS.claude), words: CONTINUE },
  },
  "picked-signin": idle({ to: () => party("security"), signedOut: true }),
  "picked-long": idle({ over: 1240 }),
  "picked-guest": { guest: true, pick: { guest: true } },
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
      ...ran([command, checker]).waiting,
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
  took: { work: "finished", took: "working" },
  "took-answered": { work: "finished", took: "answered" },
};

const name = new URLSearchParams(location.search).get("scene") ?? "quiet";
const scene = SCENES[name];
if (!scene) throw new Error("No scene " + name);

const how = scene.work ?? "running";
const running = how === "running";
const builder = party("builder");
const next = scene.waiting?.to ?? scene.pick?.to?.() ?? party("reviewer");
const to = scene.effort ? { ...next, effort: "medium" } : next;
const switched = scene.took ? party("reviewer") : builder;
const behind = (scene.queued ?? []).map((text, n) => ({ id: "b" + n, text }));
const held = scene.held
  ? [
      { id: "q1", text: "Publish the branch." },
      { id: "q2", text: "Then update the payment rules." },
    ]
  : [];

const conversation = story.items(how);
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
    harness: HARNESS.codex,
    folder: {
      path: "/Users/alex/Projects/Mori",
      name: "Mori",
      branch: { kind: "branch", name: "fix/checkout-retries" },
    },
    links: story.LINKS as never,
    // Starting the next one counts as work, with no turn of anyone's yet.
    activity:
      working || scene.waiting?.phase === "starting"
        ? "working"
        : scene.question
          ? "waiting"
          : "idle",
    turn_running: working,
    unseen: false,
    settings: story.settingsOf(HARNESS.codex) as never,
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
        message: story.DRAFT,
        files: [],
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

const mock = story.client(main);
const from = switched;
const pick = scene.pick;

mock.agents = async (id) =>
  id !== CHAT
    ? { choices: [], inputs: [], answering: null }
    : {
        choices: story.AGENTS.map((one) => story.choice(one.id)),
        inputs: [
          { message_id: "m1", agent_id: "builder", agent_name: "Builder" },
          { message_id: "m2", agent_id: "builder", agent_name: "Builder" },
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
        answering: story.choice(
          scene.guest ? "security" : scene.took ? "reviewer" : "builder",
        ),
        skipped: [],
        follows: null,
        followed_by: [],
      };
mock.previewContext = async () => [];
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
    agents: ["reviewer", "security", "writer"].map((id) => ({
      to: party(id),
      notes: [],
    })),
    harnesses: [HARNESS.claude, HARNESS.agy].map((harness) => ({
      to: { ...party(null, harness), agent: from.agent },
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
    returning: false,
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
mock.handoverSent = async () => [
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
];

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
        return story.AGENTS;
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
