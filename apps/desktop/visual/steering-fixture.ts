import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import {
  chatSnapshotSchema,
  type ChatClient,
  type TranscriptItem,
} from "@/features/chats/client";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";

/** One call the Chat screens made to the desktop bridge. */
export type BridgeCall = { method: string; id: string; text?: string };

declare global {
  interface Window {
    steering: {
      /** Every send, queue, send-now, stop and resolve call, in order. */
      calls: BridgeCall[];
      /** What the host does after Stop when a steer was left unread. */
      leaveSteerUncertain(chatId: string): Promise<void>;
    };
    unknownCommands: string[];
  }
}

const at = "2026-11-28T15:00:00Z";
const started = "2026-11-28T14:58:00Z";

// Each Chat is one harness with a Turn running; the scenarios open them by title.
const harnesses = {
  claude: { id: "claude-code", name: "Claude Code" },
  codex: { id: "codex", name: "Codex" },
  antigravity: { id: "antigravity", name: "Antigravity" },
  plain: { id: "plainbot", name: "Plainbot" },
};
const effects = {
  claude: "May interrupt tools Claude Code is running",
  codex: "Codex reads it after its current step",
  antigravity: "Antigravity reads it after its current step",
};

type Seed = {
  id: string;
  title: string;
  harness: keyof typeof harnesses;
  steering: { available: boolean; images_refused?: boolean };
  queue?: { id: string; text: string; image?: boolean; refused?: string }[];
  note?: string;
};

function working(seed: Seed): MockChat {
  const steerable = seed.steering.available;
  const items: TranscriptItem[] = [
    {
      id: seed.id + "-ask",
      at,
      kind: "user",
      text: "Run the full test suite and fix what fails.",
      delivery: "delivered",
    },
    {
      id: seed.id + "-say",
      at,
      kind: "response",
      text: "Running the suite now. Two files fail so far.",
      state: "complete",
    },
    ...(seed.note
      ? [
          {
            id: seed.id + "-note",
            at,
            kind: "marker" as const,
            reason: "note" as const,
            message: seed.note,
          },
        ]
      : []),
  ];
  return {
    updated_at: at,
    chat: chatState({
      id: seed.id,
      title: seed.title,
      harness: harnesses[seed.harness],
      activity: "working",
      doing: { label: "Running npm test", since: started },
      steering: {
        ...seed.steering,
        ...(steerable && {
          effect: effects[seed.harness as keyof typeof effects],
          interrupts_tools: seed.harness === "claude",
        }),
      },
      queue: (seed.queue ?? []).map((queued) => ({
        id: queued.id,
        text: queued.text,
        ...(queued.image && {
          attachments: [
            {
              id: queued.id + "-img",
              name: "failure.png",
              media_type: "image/png",
            },
          ],
        }),
        ...(queued.refused && { refused_steer: queued.refused }),
      })),
    }),
    items,
  };
}

const open = { available: true };
const seeds: Seed[] = [
  { id: "claude", title: "Steer Claude", harness: "claude", steering: open },
  { id: "codex", title: "Steer Codex", harness: "codex", steering: open },
  {
    id: "antigravity",
    title: "Steer Antigravity",
    harness: "antigravity",
    steering: open,
  },
  {
    id: "plain",
    title: "No steering",
    harness: "plain",
    steering: { available: false },
  },
  ...(["claude", "codex", "antigravity"] as const).map((harness): Seed => ({
    id: harness + "-queued",
    title: `Queued for ${harness}`,
    harness,
    steering: open,
    queue: [
      { id: "q1", text: "Also update the changelog" },
      { id: "q2", text: "Then bump the version" },
    ],
  })),
  {
    id: "plain-queued",
    title: "Queued without steering",
    harness: "plain",
    steering: { available: false },
    queue: [{ id: "q1", text: "Also update the changelog" }],
  },
  {
    id: "codex-image",
    title: "Queued image",
    harness: "codex",
    steering: { available: true, images_refused: true },
    queue: [{ id: "q1", text: "Why does this fail?", image: true }],
  },
  {
    id: "claude-refused",
    title: "Refused steer",
    harness: "claude",
    steering: open,
    queue: [
      {
        id: "q1",
        text: "/compact",
        refused: "a command starts a turn of its own",
      },
    ],
    // As the host words it once `readable_notice` strips the `refused_steer:` prefix.
    note: '"/compact" was not sent into the running turn because a command starts a turn of its own. It stays queued and goes as a new turn after this one.',
  },
];

// A Claude Turn that has asked a question and waits for the answer.
const asking = working({
  id: "question",
  title: "Open question",
  harness: "claude",
  steering: open,
});
asking.chat = chatState({
  id: "question",
  title: "Open question",
  harness: harnesses.claude,
  activity: "waiting",
  steering: { available: true, effect: effects.claude, interrupts_tools: true },
});
asking.items = [
  {
    id: "question-ask",
    at,
    kind: "request",
    request: "question",
    title: "What should the limiter do when Redis is unreachable?",
    options: [
      { id: "open", label: "Fail open", description: "Let logins through" },
      { id: "closed", label: "Fail closed", description: "Reject logins" },
    ],
    free_text: true,
    state: "pending",
  },
];

const mock = createMockChatClient({
  now: at,
  chats: [...seeds.map(working), asking],
});

const calls: BridgeCall[] = [];
const watched = new Set([
  "send",
  "queue",
  "sendQueuedNow",
  "stop",
  "resolveUncertain",
  "answer",
]);
// The Chat screens see the mock through this recorder, so a scenario can tell
// which bridge call a key or a click made, not only what the screen shows.
export const chatClient: ChatClient = new Proxy(mock, {
  get(target, name, receiver) {
    const value = Reflect.get(target, name, receiver) as unknown;
    if (typeof name !== "string" || !watched.has(name)) return value;
    return (...args: unknown[]) => {
      const [id, text] = args as [string, unknown];
      calls.push({
        method: name,
        id,
        ...(typeof text === "string" ? { text } : {}),
      });
      return (value as (...rest: unknown[]) => unknown).apply(target, args);
    };
  },
});

window.steering = {
  calls,
  async leaveSteerUncertain(chatId) {
    // After Stop the host cannot say whether the harness read the last steer.
    const snapshot = chatSnapshotSchema.parse(await mock.openChat(chatId));
    const steer = [...snapshot.items]
      .reverse()
      .find((item) => item.kind === "user" && item.steer);
    if (steer?.kind !== "user") throw Error("No steer to leave uncertain");
    mock.push(chatId, { ...steer, delivery: "uncertain" });
    mock.patch(chatId, {
      activity: "interrupted",
      problem: { kind: "uncertain_delivery", message_id: steer.id },
    });
  },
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
