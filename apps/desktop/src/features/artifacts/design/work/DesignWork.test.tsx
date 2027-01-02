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
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatClientContext, type ChatClient } from "@/features/chats/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  PreviewDiscussionContext,
  type PlaceMarks,
} from "../../preview-discussion";
import { useState } from "react";
import { CanvasHeaderContext } from "../canvas/header";
import { useCanvasHeader } from "../canvas/use-header";
import { TimeLineContext } from "../versions/context";
import { DesignViewer } from "../DesignViewer";

function ReviewableDesign({ solo }: { solo?: string | undefined }) {
  const canvas = useCanvasHeader();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(!open)}>
        Versions
      </button>
      {canvas.state}
      {canvas.actions}
      <CanvasHeaderContext.Provider value={canvas.header}>
        <TimeLineContext.Provider
          value={{ open, close: () => setOpen(false), setPlace: () => {} }}
        >
          <DesignViewer
            artifactId="a"
            versionId="v"
            member="index.html"
            solo={solo}
          />
        </TimeLineContext.Provider>
      </CanvasHeaderContext.Provider>
    </>
  );
}

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

/** A window of 1000 by 800 where every move is made at once. */
beforeEach(() => {
  for (const side of ["clientWidth", "clientHeight"] as const)
    vi.spyOn(HTMLElement.prototype, side, "get").mockReturnValue(
      side === "clientWidth" ? 1000 : 800,
    );
  const media = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => ({
    ...media(query),
    matches: query.includes("reduced-motion"),
  }));
});

afterEach(() => {
  cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

const secret = "a".repeat(64);
const workToken = "b".repeat(64);
const playToken = "c".repeat(64);
const design = {
  screens: [
    {
      id: "payment",
      title: "Payment",
      width: 340,
      height: 648,
      destination: { file: "index.html", query: "", hash: "payment" },
    },
  ],
  states: [],
  flows: [],
};
const marks = {
  pins: [],
  open: vi.fn(),
  pick: vi.fn(),
  relocating: false,
  cancel: vi.fn(),
};

const job = (patch: Record<string, unknown> = {}) => ({
  chat_id: "chat",
  request_id: "request",
  message_id: "message",
  agent_id: null,
  state: "working",
  turn_id: "turn",
  turn_state: "active",
  since: new Date(Date.now() - 6_000).toISOString(),
  comments: ["c1", "c2"],
  words: ["Make the total bigger", "Say what it costs"],
  again: true,
  screens: ["payment"],
  handed: [],
  attempt_id: null,
  kept: false,
  unchanged: false,
  answer: null,
  ...patch,
});

/** Only what the canvas asks a Chat for. */
function chats(
  state: Record<string, unknown> = {},
  items: Record<string, unknown>[] = [],
) {
  const calls = {
    stop: vi.fn(async () => {}),
    answer: vi.fn(async () => {}),
    removeQueued: vi.fn(async () => {}),
    continueInterrupted: vi.fn(async () => {}),
  };
  const client = new Proxy(
    {
      ...calls,
      openChat: async () => ({
        chat: {
          id: "chat",
          harness: { id: "codex", name: "Codex" },
          activity: "working",
          queue: [],
          queue_paused: false,
          links: [],
          sub_agents: [],
          problem: null,
          ...state,
        },
        items,
        cursor: 0,
      }),
      subscribe: () => () => {},
      onDroppedFiles: () => () => {},
      harnessCatalog: async () => [],
    },
    {
      get: (target, key) =>
        key in target
          ? target[key as keyof typeof target]
          : async () => undefined,
    },
  ) as unknown as ChatClient;
  return { client, calls };
}

function backend(
  jobs: Record<string, unknown>[],
  attempt: Record<string, unknown> | null = null,
  held: { discussion_id: string; words: string }[] = [],
  /** One page and no list of screens. */
  listless = false,
  /** One edit by hand is not saved yet. */
  unsaved = false,
  /** What the two picture commands answer. */
  picture: (command: string, screen: string) => unknown = () => null,
) {
  const sent: Record<string, unknown>[] = [];
  mockIPC((command, payload) => {
    if (command === "artifact_design")
      return listless ? { status: "none" } : { status: "ready", design };
    if (command === "open_artifact_preview")
      return {
        url: `http://127.0.0.1:4000/p/${secret}/index.html`,
        origin: "http://127.0.0.1:4000",
        token: secret,
        nonce: secret,
        linkNonce: secret,
        pages: ["index.html"],
      };
    if (command === "design_hand" && unsaved)
      return {
        artifact_id: "a",
        version_id: "v",
        version_number: 1,
        carried_from: null,
        choices: [],
        by: null,
        was: {},
        buttons: [],
        steps: [
          [
            {
              kind: "move",
              thing: "screen",
              id: "payment",
              from: null,
              to: { x: 40, y: 40 },
            },
          ],
        ],
        redo: false,
      };
    if (command === "design_work") return { jobs };
    if (command === "design_picture" || command === "design_draft_picture")
      return picture(command, (payload as { screen: string }).screen);
    if (command === "open_artifact_attempt_preview") {
      const token = (payload as { forPlay?: boolean }).forPlay
        ? playToken
        : workToken;
      return {
        url: `http://127.0.0.1:4000/p/${token}/index.html`,
        origin: "http://127.0.0.1:4000",
        token,
        nonce: token,
        linkNonce: token,
        pages: ["index.html"],
      };
    }
    if (command === "artifact_attempt" && attempt) return attempt;
    if (command === "design_waiting") return [];
    if (command === "design_answerers")
      return {
        list: ["chat", "maker"].map((id) => ({
          value: `chat:${id}`,
          kind: "chat",
          name: id === "chat" ? "Checkout" : "First draft",
          about: "",
          harness: "codex",
          agent_id: null,
          uses: null,
          off: null,
        })),
        default: "chat:maker",
        continues: null,
        away: null,
      };
    if (command === "design_requests")
      return {
        at_work: false,
        requests: [],
        maker: { chat_id: "maker", title: null },
        held,
      };
    if (command === "agent_list") return [];
    if (command === "design_send") {
      sent.push((payload as { send: Record<string, unknown> }).send);
      return { chat_id: "chat" };
    }
    return null;
  });
  return { sent };
}

function open(client: ChatClient, solo?: string, shown: PlaceMarks = marks) {
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <PreviewDiscussionContext.Provider
          value={{ onFacts: vi.fn(), marks: shown }}
        >
          <ReviewableDesign solo={solo} />
        </PreviewDiscussionContext.Provider>
      </ChatClientContext>
    </TestReads>,
  );
}

describe("following an Agent on the canvas", () => {
  it("says who works on which screen and stops it with the Chat's Stop", async () => {
    backend([job()]);
    const { client, calls } = chats();
    open(client);

    expect(await screen.findByText("Codex is changing Payment")).toBeDefined();
    expect(
      await screen.findByLabelText("Codex is working on this screen"),
    ).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(calls.stop).toHaveBeenCalledWith("chat");
  });

  it.each([
    [24, "rgb(24, 24, 24)"],
    [242, ""],
  ])(
    "uses a pictured screen's own ground when a working screen has a corner of %i",
    async (channel, paper) => {
      const drawImage = vi.fn();
      vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
        drawImage,
        getImageData: () => ({
          data: new Uint8ClampedArray([channel, channel, channel, 255]),
        }),
      } as unknown as CanvasRenderingContext2D);
      backend([job()], null, [], false, false, () => ({
        status: "ready",
        url: "data:image/png;base64,c2F2ZWQ=",
      }));
      open(chats().client);

      const image = await waitFor(() => {
        const pictured = document.querySelector<HTMLImageElement>(
          "[data-busy] .design-screen-page > img",
        );
        expect(pictured).toHaveProperty("isConnected", true);
        return pictured!;
      });
      fireEvent.load(image);
      expect(drawImage).toHaveBeenCalledOnce();
      expect(
        image.parentElement?.style.getPropertyValue("--picture-paper"),
      ).toBe(paper);
    },
  );

  it("says that a screen this version does not have yet is drawn", async () => {
    const later = { ...design.screens[0]!, id: "later", title: "Pay later" };
    backend([job({ screens: ["later"], attempt_id: "attempt" })], {
      id: "attempt",
      artifact_id: "a",
      artifact_type: "design",
      title: "Checkout",
      number: 2,
      starting_version_id: "v",
      state: "writing",
      reason: null,
      error: null,
      error_code: null,
      note: null,
      agent: null,
      chat_id: "chat",
      started_at: "2026-12-22T10:00:00.000Z",
      last_activity_at: "2026-12-22T10:00:00.000Z",
      planned: 2,
      done: 1,
      unit: null,
      missing: ["later"],
      version_id: null,
      chat: null,
      parts: [],
      files: [],
      design: { ...design, screens: [...design.screens, later] },
    });
    const { client } = chats();
    open(client);

    expect(await screen.findByText("Codex is drawing Pay later")).toBeDefined();
  });

  it.each([
    [
      "the saved version's picture until there is one of the work",
      "later",
      "c2F2ZWQ=",
    ],
    ["the picture of the work once it is drawn", "ready", "d29yaw=="],
    ["unfinished work outside the time line", "stopped", "d29yaw=="],
  ])(
    "shows a screen that was changed and not saved as %s",
    async (_, status, png) => {
      backend(
        [
          job({
            attempt_id: "attempt",
            handed: ["payment"],
            ...(status === "stopped" && {
              state: "stopped",
              turn_state: "interrupted",
            }),
          }),
        ],
        {
          id: "attempt",
          artifact_id: "a",
          artifact_type: "design",
          title: "Checkout",
          number: 2,
          starting_version_id: "v",
          state: "writing",
          reason: null,
          error: null,
          error_code: null,
          note: null,
          agent: null,
          chat_id: "chat",
          started_at: "2026-12-22T10:00:00.000Z",
          last_activity_at: "2026-12-22T10:00:00.000Z",
          planned: 1,
          done: 1,
          unit: null,
          missing: [],
          version_id: null,
          chat: null,
          parts: [
            {
              screen: design.screens[0],
              delivered: true,
              files: ["index.html"],
            },
          ],
          files: [
            {
              name: "index.html",
              role: "page",
              primary: true,
              file_id: "new",
              filename: "index.html",
              size_bytes: 1,
              locator: "new/index.html",
              target: null,
              missing: null,
            },
          ],
          design,
        },
        [],
        false,
        false,
        (command) =>
          command === "design_picture"
            ? { status: "ready", url: "data:image/png;base64,c2F2ZWQ=" }
            : status !== "later"
              ? { status: "ready", url: "data:image/png;base64,d29yaw==" }
              : { status },
      );
      const { client } = chats();
      open(client);

      const image = () =>
        document
          .querySelector('[data-screen="payment"] img')
          ?.getAttribute("src");
      await waitFor(() => expect(image()).toBe(`data:image/png;base64,${png}`));
      if (status === "stopped") {
        expect(isInaccessible(screen.getByText("Unfinished"))).toBe(false);
        fireEvent.click(screen.getByRole("button", { name: "Versions" }));
        expect(screen.queryByText("Unfinished")).toBeNull();
        await waitFor(() =>
          expect(image()).toBe("data:image/png;base64,c2F2ZWQ="),
        );
        fireEvent.click(screen.getByRole("button", { name: "Versions" }));
        await waitFor(() =>
          expect(image()).toBe("data:image/png;base64,d29yaw=="),
        );
        // Playing this screen must show the same work as the canvas.
        fireEvent.click(await screen.findByRole("button", { name: "Play" }));
        const player = await screen.findByRole("dialog", { name: "Play" });
        await waitFor(() =>
          expect(player.querySelector("iframe")?.src).toContain(
            `/p/${playToken}/index.html`,
          ),
        );
      }
    },
  );

  it("keeps a picture over an unfinished page that loads without a preview bridge", async () => {
    backend(
      [job({ attempt_id: "attempt", handed: ["payment"] })],
      {
        id: "attempt",
        artifact_id: "a",
        artifact_type: "design",
        title: "Checkout",
        number: 2,
        starting_version_id: "v",
        state: "unfinished",
        reason: "stopped",
        error: null,
        error_code: null,
        note: null,
        agent: null,
        chat_id: "chat",
        started_at: "2026-12-22T10:00:00.000Z",
        last_activity_at: "2026-12-22T10:00:00.000Z",
        planned: 1,
        done: 1,
        unit: null,
        missing: [],
        version_id: null,
        chat: null,
        parts: [
          { screen: design.screens[0], delivered: true, files: ["index.html"] },
        ],
        files: [],
        design,
      },
      [],
      false,
      false,
      () => ({ status: "ready", url: "data:image/png;base64,c2F2ZWQ=" }),
    );
    open(chats().client);

    const frame = await screen.findByLabelText("Payment", {
      selector: "iframe",
    });
    fireEvent.load(frame);
    await act(async () => {
      await new Promise<void>((resolve) =>
        requestAnimationFrame(() =>
          requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        ),
      );
    });
    expect(frame.hasAttribute("data-drawn")).toBe(false);
    expect(document.querySelector('[data-screen="payment"] img')).toBeTruthy();
  });

  it("keeps a screen's pins while what was drawn for it is being opened", async () => {
    backend([job({ attempt_id: "attempt", handed: ["payment"] })], {
      id: "attempt",
      artifact_id: "a",
      artifact_type: "design",
      title: "Checkout",
      number: 2,
      starting_version_id: "v",
      state: "writing",
      reason: null,
      error: null,
      error_code: null,
      note: null,
      agent: null,
      chat_id: "chat",
      started_at: "2026-12-22T10:00:00.000Z",
      last_activity_at: "2026-12-22T10:00:00.000Z",
      planned: 1,
      done: 1,
      unit: null,
      missing: [],
      version_id: null,
      chat: null,
      parts: [{ screen: design.screens[0], delivered: true, files: [] }],
      files: [],
      design,
    });
    const { client } = chats();
    open(client, undefined, {
      ...marks,
      pins: [
        {
          id: "d1",
          number: 1,
          count: 1,
          current: false,
          locator: {
            kind: "design",
            screen: "payment",
            state: null,
            flow: null,
            step: null,
            title: "Payment",
            selector: null,
            words: "Area",
            control: false,
            x: 100,
            y: 100,
            width: 100,
            height: 100,
          },
        },
      ],
    });

    // The screen waits for its page; its comment does not go meanwhile.
    await waitFor(() =>
      expect(document.querySelector('[data-frame="loading"]')).not.toBeNull(),
    );
    expect(
      screen.getByRole("button", { name: "Comment 1 on Area" }),
    ).toBeDefined();
  });

  it("shows the work on a Design of one page without a list too", async () => {
    backend([job()], null, [], true);
    const { client, calls } = chats();
    open(client, "Gift card");

    expect(
      await screen.findByText(/Codex is changing/, undefined, {
        timeout: 4000,
      }),
    ).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(calls.stop).toHaveBeenCalledWith("chat");
  });

  it("queues what is typed for the Chat at work, which cannot be changed", async () => {
    const { sent } = backend([job()]);
    const { client } = chats();
    open(client);

    const ask = await screen.findByPlaceholderText("Queue a change…");
    expect(
      (
        await screen.findByRole<HTMLButtonElement>("button", {
          name: "Sending to Checkout. Choose who answers",
        })
      ).disabled,
    ).toBe(true);
    // Stop stands alone until there are words to queue.
    expect(screen.queryByRole("button", { name: "Queue" })).toBeNull();
    fireEvent.change(ask, { target: { value: "Let people pay later" } });
    fireEvent.click(screen.getByRole("button", { name: "Queue" }));

    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]).toMatchObject({
      chat_id: "chat",
      words: "Let people pay later",
    });
  });

  it("answers an approval with the Chat's own card", async () => {
    backend([job()]);
    const { client, calls } = chats({ activity: "waiting" }, [
      {
        kind: "request",
        id: "r1",
        seq: 1,
        turn_id: "turn",
        request: "approval",
        title: "Codex wants to run",
        subject: "npm run tokens",
        options: [
          { id: "allow", label: "Allow once", approval_scope: "allow_once" },
          { id: "deny", label: "Decline", approval_scope: "deny_once" },
        ],
        free_text: false,
        state: "pending",
      },
    ]);
    open(client);

    fireEvent.click(await screen.findByRole("button", { name: /Allow once/ }));
    await waitFor(() =>
      expect(calls.answer).toHaveBeenCalledWith("chat", "r1", {
        option_id: "allow",
      }),
    );
  });

  it("keeps a later request as Next, which can be taken back", async () => {
    backend([
      job(),
      job({
        request_id: "later",
        message_id: "queued",
        state: "waiting",
        turn_id: null,
        comments: ["c3"],
        words: ["Let people pay later"],
      }),
    ]);
    const { client, calls } = chats({ queue: [{ id: "queued" }] });
    open(client);

    expect(await screen.findByText("Let people pay later")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Take back" }));
    expect(calls.removeQueued).toHaveBeenCalledWith("chat", "queued");
  });

  it("says why what waits cannot go, and asks somebody else", async () => {
    const { sent } = backend([
      job({
        request_id: "later",
        message_id: "queued",
        state: "waiting",
        turn_id: null,
        comments: ["c3"],
        words: ["Let people pay later"],
      }),
    ]);
    const { client, calls } = chats({
      activity: "idle",
      queue: [{ id: "queued" }],
      queue_paused: true,
    });
    open(client);

    expect(
      await screen.findByText("This Chat’s queue is paused."),
    ).toBeDefined();
    // Who else there is comes from its own read, after the queue's.
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "Choose another" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "First draft" }),
    );

    await waitFor(() => expect(sent).toHaveLength(1));
    // The app sends what it stored, and takes it out of the held queue itself.
    expect(sent[0]).toMatchObject({ chat_id: "maker", again: "later" });
    expect(calls.removeQueued).not.toHaveBeenCalled();
  });

  it("offers Continue after a Stop and says whether work was kept", async () => {
    backend([job({ state: "stopped", turn_state: "interrupted", kept: true })]);
    const { client, calls } = chats({ activity: "interrupted" });
    open(client);

    await screen.findByText("You stopped Codex. What it made is kept.");
    fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
    expect(calls.continueInterrupted).toHaveBeenCalledWith("chat", "turn");
  });

  it("offers to try again once a limit ends while the canvas is open", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const resets = Math.floor(Date.now() / 1000) + 30;
      backend([job({ state: "unanswered", turn_state: "failed" })]);
      const { client } = chats({
        activity: "failed",
        problem: {
          kind: "usage_limit",
          title: "Codex usage limit reached",
          blocks_send: true,
          resets_at: resets,
        },
      });
      open(client);
      await screen.findByRole("button", { name: "Continue then" });
      expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();

      await act(() => vi.advanceTimersByTimeAsync(90_000));

      await screen.findByRole("button", { name: "Try again" });
      expect(
        screen.queryByRole("button", { name: "Continue then" }),
      ).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("says when a usage limit ends", async () => {
    const resets = Math.floor(Date.now() / 1000) + 3600;
    backend([job({ state: "unanswered", turn_state: "failed" })]);
    const { client } = chats({
      activity: "failed",
      problem: {
        kind: "usage_limit",
        title: "Codex usage limit reached",
        blocks_send: true,
        resets_at: resets,
      },
    });
    open(client);

    expect(
      await screen.findByText(/Codex reached your usage limit. It resets at/),
    ).toBeDefined();
    expect(
      await screen.findByRole("button", { name: "Choose another" }),
    ).toBeDefined();
  });

  it.each([
    [[], "Your comments are still here and the Design is unchanged."],
    [["payment"], "Your comments are still here. What it made is kept."],
  ])(
    "sends the same request again after a failure with %j handed over",
    async (handed, explanation) => {
      const { sent } = backend([
        job({ state: "unanswered", turn_state: "failed", handed }),
      ]);
      const { client } = chats({ activity: "failed" });
      open(client);

      expect(await screen.findByText("Couldn’t finish Payment")).toBeDefined();
      expect(
        isInaccessible(
          await screen.findByText(
            `Codex stopped with an error. ${explanation}`,
          ),
        ),
      ).toBe(false);
      fireEvent.click(screen.getByRole("button", { name: "Try again" }));
      await waitFor(() => expect(sent).toHaveLength(1));
      expect(sent[0]).toMatchObject({
        chat_id: "chat",
        again: "request",
        version_id: "v",
      });
    },
  );

  it("gives the comments of a request without a result back to the field", async () => {
    const { sent } = backend(
      [job({ state: "unanswered", turn_state: "failed" })],
      null,
      [
        { discussion_id: "c1", words: "Make the total bigger" },
        { discussion_id: "c2", words: "Say what it costs" },
      ],
    );
    const { client } = chats({ activity: "failed" });
    open(client);

    await screen.findByPlaceholderText("Add anything else…");
    screen.getByRole("button", { name: "2 comments" });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]).toMatchObject({ discussion_ids: ["c1", "c2"] });
  });

  it("asks somebody else the same after a failure, beside trying again", async () => {
    const { sent } = backend([
      job({ state: "unanswered", turn_state: "failed" }),
    ]);
    const { client } = chats({ activity: "failed" });
    open(client);

    await screen.findByRole("button", { name: "Try again" });
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "Choose another" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "First draft" }),
    );
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]).toMatchObject({ chat_id: "maker", again: "request" });
  });

  it("offers nothing to send where every comment of it is closed", async () => {
    backend([job({ state: "unanswered", turn_state: "failed", again: false })]);
    const { client } = chats({ activity: "failed" });
    open(client);

    expect(await screen.findByText("Couldn’t finish Payment")).toBeDefined();
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Choose another" })).toBeNull();
  });

  it("says that nothing changed, with the Agent's words", async () => {
    backend([
      job({
        state: "answered",
        turn_state: "completed",
        unchanged: true,
        answer: "The card fields already have labels.",
      }),
    ]);
    const { client } = chats({ activity: "idle" });
    open(client);

    expect(
      await screen.findByText(
        "The card fields already have labels. No new version was saved.",
      ),
    ).toBeDefined();
    // The words and the cross, nothing to send once more.
    expect(screen.queryByRole("button", { name: "Ask again" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    await waitFor(() =>
      expect(screen.queryByText(/No new version was saved/)).toBeNull(),
    );
  });
});

describe("what needs you, while an edit by hand is not saved", () => {
  it("shows the Agent's approval over your edits", async () => {
    backend([job()], null, [], false, true);
    const { client } = chats({ activity: "waiting" }, [
      {
        kind: "request",
        id: "r1",
        seq: 1,
        turn_id: "turn",
        request: "approval",
        title: "Codex wants to run",
        subject: "npm run tokens",
        options: [
          { id: "allow", label: "Allow once", approval_scope: "allow_once" },
        ],
        free_text: false,
        state: "pending",
      },
    ]);
    open(client);

    expect(
      await screen.findByRole("button", { name: /Allow once/ }),
    ).toBeDefined();
    expect(screen.queryByRole("button", { name: "Save version" })).toBeNull();
  });

  it("offers Continue after a Stop, over your edits", async () => {
    backend(
      [job({ state: "stopped", turn_state: "interrupted" })],
      null,
      [],
      false,
      true,
    );
    const { client } = chats({ activity: "interrupted" });
    open(client);

    expect(
      await screen.findByRole("button", { name: "Continue" }),
    ).toBeDefined();
    expect(screen.queryByRole("button", { name: "Save version" })).toBeNull();
  });

  it("keeps your edits over an Agent that only works", async () => {
    backend([job()], null, [], false, true);
    const { client } = chats();
    open(client);

    expect(
      await screen.findByRole("button", { name: "Save version" }),
    ).toBeDefined();
  });
});
