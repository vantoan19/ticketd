// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  isInaccessible,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { artifactDesign } from "@/lib/api/artifact-design";
import { ChatClientContext, type ChatClient } from "@/features/chats/client";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { useSend } from "../comments/use-send";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DesignTalk } from "./DesignTalk";

Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  clearMocks();
});

const at = new Date().toISOString();
const spot = {
  revision_id: "r",
  payload_id: "p",
  filename: "index.html",
  artifact: { version_id: "v1", member: "index.html" },
  locator: {
    kind: "design",
    screen: "payment",
    state: null,
    flow: null,
    step: null,
    title: "Payment",
    selector: "#total",
    words: "Total",
    control: false,
    x: 0,
    y: 5000,
    width: 100,
    height: 100,
  },
};
const chapters = [
  { version_id: "v1", number: 1, note: "The first one", at, by: null },
  { version_id: "v2", number: 2, note: "Bigger total", at, by: "Codex" },
];
const entry = (
  key: string,
  version_id: string | null,
  body: Record<string, unknown>,
) => ({ key, cursor: key, version_id, at, body });
const message = entry("m:1", "v2", {
  kind: "message",
  message: {
    chat_id: "chat",
    chat_title: "Checkout",
    message_id: "1",
    request_id: "send",
    words: "Both on Payment.",
    trashed: false,
    attachments: ["sketch.png"],
    pins: [
      {
        discussion_id: "c1",
        words: "Make the total bigger",
        pinned: spot,
        resolved: false,
        shared: true,
        reply: "It is twice the size.",
        more: [],
      },
    ],
    about: null,
    state: "answered",
    answer: {
      by: "Codex",
      at: "2026-11-10T10:00:30Z",
      agent_id: null,
      harness: "codex",
      text: "Done.",
      change: null,
      question: null,
      kept: false,
    },
  },
});

const working = entry("m:2", null, {
  kind: "message",
  message: {
    ...(message.body.message as Record<string, unknown>),
    message_id: "2",
    request_id: "more",
    words: "And the title.",
    pins: [],
    state: "working",
    answer: {
      by: "Codex",
      at: "2026-11-10T10:00:30Z",
      agent_id: null,
      harness: "codex",
      text: null,
      change: null,
      question: null,
      kept: false,
    },
  },
});
const asks = entry("c:2", null, {
  kind: "comment",
  comment: {
    pin: {
      discussion_id: "q1",
      words: "Which colour?",
      pinned: null,
      resolved: false,
      shared: true,
      reply: null,
      more: [],
    },
    by: "Codex",
    question: {
      discussion_id: "q1",
      artifact_id: "a",
      title: "Checkout",
      question: "Which colour?",
      answers: ["Green", "Blue"],
      asked_by: "Codex",
      asked_at: at,
      open: true,
      pinned: null,
      chat_id: "chat",
      agent_id: null,
    },
  },
});

function backend(more: ReturnType<typeof entry>[] = [], send?: () => void) {
  const queries: Record<string, unknown>[] = [];
  mockIPC((command, payload) => {
    if (command === "design_send") {
      send?.();
      return { chat_id: "chat" };
    }
    if (command !== "design_conversation") return null;
    const { query } = payload as { query: Record<string, unknown> };
    queries.push(query);
    return {
      entries:
        query.filter === "all"
          ? [
              entry("v:v1", "v1", { kind: "chapter" }),
              entry("v:v2", "v2", { kind: "chapter" }),
              message,
              entry("a:1", "v2", { kind: "approved", by: null }),
              ...more,
            ]
          : [],
      before: null,
      chapters,
      open: 1,
    };
  });
  return { queries };
}

function open(
  extra: Partial<ComponentProps<typeof DesignTalk>> = {},
  signal = fakeChangeSignal(),
) {
  const actions = {
    showVersion: vi.fn(),
    goTo: vi.fn(),
    showScreen: vi.fn(),
    showChange: vi.fn(),
    openChat: vi.fn(),
    resolve: vi.fn(),
    answer: vi.fn(async () => true),
    numberOf: () => 1,
    onClose: vi.fn(),
  };
  const client = new Proxy(
    { subscribe: () => () => {}, harnessCatalog: async () => [] },
    {
      get: (target, key) =>
        key in target
          ? target[key as keyof typeof target]
          : async () => undefined,
    },
  ) as unknown as ChatClient;
  render(
    <TestReads signal={signal}>
      <ChatClientContext value={client}>
        <DesignTalk artifactId="a" versionId="v2" {...actions} {...extra} />
      </ChatClientContext>
    </TestReads>,
  );
  return actions;
}

describe("the conversation about a Design", () => {
  it("says what was kept when the Agent was stopped", async () => {
    backend(
      [false, true].map((kept) =>
        entry(`stopped:${kept}`, null, {
          kind: "message",
          message: {
            ...(working.body.message as Record<string, unknown>),
            message_id: `stopped:${kept}`,
            state: "stopped",
            answer: {
              by: "Codex",
              at,
              agent_id: null,
              harness: "codex",
              text: null,
              change: null,
              question: null,
              kept,
            },
          },
        }),
      ),
    );
    open();
    expect(
      isInaccessible(
        await screen.findByText("You stopped Codex. What it made is kept."),
      ),
    ).toBe(false);
    expect(
      isInaccessible(
        screen.getByText("You stopped Codex. Nothing was changed."),
      ),
    ).toBe(false);
  });

  it("darkens a version's head only while that version is looked back at", async () => {
    backend();
    open();
    const head = await screen.findByRole("button", {
      name: /^Show Version 2/,
    });
    expect(head.getAttribute("data-marked")).toBeNull();

    cleanup();
    open({ looking: true });
    const marked = await screen.findByRole("button", {
      name: /^Show Version 2/,
    });
    expect(marked.getAttribute("data-marked")).toBe("true");
  });

  it("tells it version by version, each comment with its answer", async () => {
    backend();
    const actions = open();

    const chapter = await screen.findByRole("list", {
      name: "Version 2: Bigger total",
    });
    expect(within(chapter).getByText("Both on Payment.")).toBeDefined();
    fireEvent.click(
      within(chapter).getByRole("button", { name: "With sketch.png" }),
    );
    expect(actions.openChat).toHaveBeenCalledWith("chat", "1");
    expect(within(chapter).getByText("It is twice the size.")).toBeDefined();
    expect(within(chapter).getByText("You approved v2")).toBeDefined();
    // An Agent's words say when, as the Chat does.
    expect(
      chapter.querySelector('time[datetime="2026-11-10T10:00:30Z"]'),
    ).not.toBeNull();
    // A version with nothing said is still a chapter.
    expect(
      screen.getByRole("heading", { name: /The first one/ }),
    ).toBeDefined();

    fireEvent.click(
      screen.getByRole("button", { name: "Show Version 1: The first one" }),
    );
    expect(actions.showVersion).toHaveBeenCalledWith("v1");

    fireEvent.click(
      screen.getByRole("button", {
        name: "Comment, Make the total bigger, Total, Payment, v1",
      }),
    );
    expect(actions.goTo).toHaveBeenCalledWith(
      expect.objectContaining({ discussion_id: "c1" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Resolve comment" }));
    expect(actions.resolve).toHaveBeenCalledWith("c1", true);
  });

  it("says what an Agent is doing, and stops it", async () => {
    backend([working]);
    const stop = vi.fn();
    open({
      doing: () => ({ words: "is changing Payment", since: null, stop }),
    });

    const next = await screen.findByRole("list", { name: "Next version" });
    expect(within(next).getByText("is changing Payment")).toBeDefined();
    fireEvent.click(within(next).getByRole("button", { name: "Stop" }));
    expect(stop).toHaveBeenCalled();
  });

  it("takes one of an Agent's ready answers", async () => {
    backend([asks]);
    const actions = open();

    fireEvent.click(await screen.findByRole("button", { name: "Blue" }));
    expect(actions.answer).toHaveBeenCalledWith(
      expect.objectContaining({ discussion_id: "q1" }),
      "Blue",
    );
  });

  it("says a question once, and leads to a screen it names", async () => {
    vi.spyOn(artifactDesign, "status").mockResolvedValue({
      status: "ready",
      design: {
        screens: [
          { id: "card", title: "Card" },
          { id: "declined", title: "Card declined" },
        ],
      },
    } as unknown as Awaited<ReturnType<typeof artifactDesign.status>>);
    const question = "Should Card declined show the total too?";
    backend([
      entry("m:3", "v2", {
        kind: "message",
        message: {
          ...(message.body.message as Record<string, unknown>),
          message_id: "3",
          request_id: "asked",
          pins: [],
          answer: {
            by: "Codex",
            at: null,
            agent_id: null,
            harness: "codex",
            text: `I also looked at the screens after it. ${question}`,
            change: null,
            kept: false,
            question: {
              ...(asks.body.comment as { question: object }).question,
              question,
              answers: ["Yes, add it"],
            },
          },
        },
      }),
    ]);
    const actions = open();

    fireEvent.click(
      await screen.findByRole("button", { name: "Card declined" }),
    );
    expect(actions.showScreen).toHaveBeenCalledWith("declined");
    expect(screen.getAllByText(/show the total too\?/)).toHaveLength(1);
    screen.getByRole("button", { name: "Yes, add it" });
  });

  it("keeps the reading position for incoming words and follows a local Send", async () => {
    const signal = fakeChangeSignal();
    const latest: ReturnType<typeof entry>[] = [];
    const say = (id: string, words: string) =>
      entry(`m:${id}`, null, {
        kind: "message",
        message: {
          ...(working.body.message as Record<string, unknown>),
          words,
          message_id: id,
        },
      });
    backend(latest, () => latest.push(say("4", "My new words.")));
    function Footer() {
      const send = useSend("a", "v2");
      return (
        <button
          type="button"
          onClick={() => {
            void send.send([], "My new words.", undefined, {
              ...(
                asks.body.comment as {
                  question: NonNullable<Parameters<typeof send.send>[3]>;
                }
              ).question,
            });
          }}
        >
          Send
        </button>
      );
    }
    open({ footer: <Footer /> }, signal);

    const older = await screen.findByText("Both on Payment.");
    const scroll = older.closest<HTMLElement>(".discussion-scroll")!;
    Object.defineProperties(scroll, {
      scrollHeight: { get: () => 400 + latest.length * 50 },
      clientHeight: { value: 100 },
    });
    scroll.scrollTop = 200;
    fireEvent.scroll(scroll);
    expect(
      isInaccessible(screen.getByRole("button", { name: "Jump to latest" })),
    ).toBe(false);

    latest.push(say("3", "Somebody else's words."));
    act(() => signal.change());
    await screen.findByText("Somebody else's words.");
    expect(scroll.scrollTop).toBe(200);
    expect(
      isInaccessible(screen.getByRole("button", { name: "Jump to latest" })),
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByText("My new words.");
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: "Jump to latest" }),
      ).toBeNull(),
    );
    expect(scroll.scrollTop).toBeGreaterThan(200);
  });

  it("shows only what is open or resolved when asked", async () => {
    const { queries } = backend();
    open();
    await screen.findByText("Both on Payment.");

    fireEvent.click(screen.getByRole("radio", { name: /Resolved/ }));
    expect(await screen.findByText("Nothing here yet.")).toBeDefined();
    fireEvent.click(screen.getByRole("radio", { name: /Open/ }));
    expect(await screen.findByText("Nothing is open.")).toBeDefined();
    expect(queries.map((query) => query.filter)).toEqual([
      "all",
      "resolved",
      "open",
    ]);
  });
});
