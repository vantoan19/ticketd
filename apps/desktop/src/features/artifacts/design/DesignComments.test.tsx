// @vitest-environment jsdom
import { useState } from "react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import {
  PreviewDiscussionContext,
  type PlaceMarks,
} from "../preview-discussion";
import {
  ChatClientContext,
  unavailableChatClient,
} from "@/features/chats/client";
import {
  captureChatAttachment,
  NO_ATTACHMENTS,
} from "@/features/chats/composer-attachments";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import { Composer } from "@/features/chats/Composer";
import { ComposerDraft } from "@/features/chats/drafts";
import { OutOfSight } from "@/lib/back-layers";
import { TestReads } from "@/lib/workspace-reads/testing";
import type { DesignRequest } from "@/lib/api/design-requests";
import { ComposerDesignComments } from "./comments/ComposerDesignComments";
import { showBeside } from "./comments/beside";
import { DesignViewer } from "./DesignViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

// Frames are drawn only where the canvas has a size.
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => 1000,
  });
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get: () => 800,
  });
});

/** Captures what is picked, up to 64 bytes. */
const chats = new Proxy(unavailableChatClient, {
  get: (none, method) =>
    method === "captureAttachment"
      ? (file: File) => captureChatAttachment(file, 64)
      : (Reflect.get(none, method) as unknown),
});

/** A test that reads the calls sets up the backend itself. */
let mocked = false;

afterEach(() => {
  mocked = false;
  cleanup();
  clearMocks();
  localStorage.clear();
});

const secret = "a".repeat(64);
const origin = "http://127.0.0.1:4000";
const session = {
  url: `${origin}/p/${secret}/index.html`,
  origin,
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};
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
  flows: [{ id: "checkout", title: "Checkout", steps: ["payment"] }],
};
const pay = {
  selector: "#app > button:nth-of-type(1)",
  words: "Pay $54.00",
  name: "Pay $54.00 button",
  control: true,
  x: 20,
  y: 560,
  width: 300,
  height: 48,
};

function marks(patch: Partial<PlaceMarks> = {}): PlaceMarks {
  return {
    pins: [],
    open: vi.fn<PlaceMarks["open"]>(),
    pick: vi.fn<PlaceMarks["pick"]>(),
    relocating: false,
    cancel: vi.fn<PlaceMarks["cancel"]>(),
    ...patch,
  };
}

const answerer = (patch: Record<string, unknown>) => ({
  about: "",
  agent_id: null,
  uses: null,
  off: null,
  ...patch,
});
/** The Chat that made it, and a harness this app has never heard of. */
const answerers = {
  list: [
    answerer({
      value: "chat:maker",
      kind: "chat",
      name: "Bag page",
      harness: "codex",
    }),
    answerer({
      value: "harness:zed",
      kind: "harness",
      name: "Zed",
      harness: "zed",
    }),
  ],
  default: "chat:maker",
  continues: { chat_id: "maker", title: "Bag page" },
  away: null,
};

/** A pretend backend that keeps what waits and records what is sent. */
function backend(
  waiting: Record<string, unknown>[] = [],
  stands: {
    who?: unknown;
    requests?: unknown[];
    held?: unknown[];
    questions?: unknown[];
    threadAt?: string;
    /** How many Sends fail before one leaves. */
    refuses?: number;
    /** Every Send waits for this before it leaves. */
    leaves?: Promise<void>;
    /** A Send takes what it carries from what waits, as the Workspace does. */
    takes?: boolean;
    /** What the Workspace numbers each comment. */
    numbers?: Record<string, number>;
  } = {},
) {
  const kept = [...waiting];
  const calls: [string, Record<string, unknown>][] = [];
  mockIPC((command, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push([command, args]);
    if (command === "artifact_design") return { status: "ready", design };
    if (command === "open_artifact_preview") return session;
    if (command === "design_waiting") return [...kept];
    if (command === "design_comment_numbers") return stands.numbers ?? {};
    if (command === "design_requests")
      return {
        requests: stands.requests ?? [],
        maker: { chat_id: "maker", title: null },
        at_work: false,
        held: stands.held ?? [],
      };
    if (command === "design_questions") return stands.questions ?? [];
    if (command === "design_answerers") return stands.who ?? answerers;
    if (command === "design_sent_lines") return [];
    if (command === "agent_list") return [];
    if (command === "design_send") {
      if (stands.refuses) {
        stands.refuses -= 1;
        throw {
          code: "failed",
          message: "Chat attachments could not be sent.",
        };
      }
      if (stands.leaves)
        return stands.leaves.then(() => ({ chat_id: "maker" }));
      if (stands.takes) {
        const { discussion_ids } = args.send as { discussion_ids: string[] };
        for (const id of discussion_ids)
          kept.splice(
            kept.findIndex((one) => one.discussion_id === id),
            1,
          );
      }
      return { chat_id: "maker" };
    }
    if (command === "discussion_thread")
      return thread(args.id as string, stands.threadAt);
    if (command === "design_waiting_keep") {
      const draft = args.draft as Record<string, unknown>;
      // A reply names no place of its own.
      const spot = draft.spot as { member: string; locator: unknown } | null;
      const row = waits({
        discussion_id: draft.discussion_id ?? "new",
        words: draft.words,
        locator: spot?.locator ?? place,
        reply: !spot,
        revision: Number(draft.revision) + 1,
      });
      const at = kept.findIndex(
        (one) => one.discussion_id === row.discussion_id,
      );
      kept.splice(at < 0 ? kept.length : at, 1, row);
      return row;
    }
    if (command === "design_waiting_delete") {
      const at = kept.findIndex(
        (one) => one.discussion_id === args.discussionId,
      );
      return kept.splice(at, 1)[0] ?? null;
    }
    return null;
  });
  return {
    calls,
    sent: (command: string) =>
      calls.filter(([name]) => name === command).map(([, args]) => args),
  };
}

const place = {
  kind: "design",
  screen: "payment",
  state: null,
  flow: "checkout",
  step: 1,
  title: "Payment",
  selector: pay.selector,
  words: pay.name,
  control: true,
  x: 588,
  y: 8642,
  width: 8824,
  height: 741,
};

function waits(patch: Record<string, unknown>): Record<string, unknown> {
  return {
    discussion_id: "w1",
    artifact_id: "a",
    version_id: "v",
    version_number: 1,
    member: "index.html",
    locator: place,
    words: "Make it wider",
    note: false,
    reply: false,
    revision: 1,
    sending: null,
    gone: false,
    ...patch,
  };
}

/** A sent comment with the Agent's words for it. */
function thread(id: string, at = "2027-01-01T08:00:00Z") {
  const entry = (patch: Record<string, unknown>) => ({
    id: "e1",
    discussion_id: id,
    parent_id: null,
    body: "This button is too small.",
    editing_agent: null,
    created_at: at,
    updated_at: at,
    ...patch,
  });
  return {
    discussion: {
      id,
      source: { kind: "artifact", id: "a" },
      anchor: null,
      file: null,
      anchor_state: { state: "whole" },
      resolved_at: null,
      created_at: "2027-01-01T08:00:00Z",
      updated_at: "2027-01-01T08:00:00Z",
      entry_count: 2,
      first_entry: entry({}),
      outcomes: [],
    },
    entries: [
      entry({}),
      entry({
        id: "e2",
        body: "It is now full width.",
        editing_agent: "Codex",
      }),
    ],
    next_offset: null,
  };
}

/** A shared pin on the Pay button, as the Discussion gives it. */
const sentPin = (id: string, words: string) => ({
  id,
  number: 1,
  count: 1,
  current: false,
  locator: place as never,
  items: [{ id, words }],
});

function open(given: PlaceMarks, old = false) {
  if (!mocked) backend();
  const onFacts = vi.fn();
  const viewer = (
    given: PlaceMarks,
    version = "v",
    artifactId = "a",
    away = false,
  ) => (
    <TestReads>
      <ChatClientContext.Provider value={chats}>
        <PreviewDiscussionContext.Provider value={{ onFacts, marks: given }}>
          <OutOfSight when={away}>
            <DesignViewer
              artifactId={artifactId}
              name="Checkout"
              versionId={version}
              member="index.html"
              old={old}
            />
          </OutOfSight>
        </PreviewDiscussionContext.Provider>
      </ChatClientContext.Provider>
    </TestReads>
  );
  const { rerender } = render(viewer(given));
  return {
    marked: (next: PlaceMarks) => rerender(viewer(next)),
    arrives: (version: string) => rerender(viewer(given, version)),
    turnsTo: (artifactId: string) => rerender(viewer(given, "v", artifactId)),
    putAway: (away: boolean) => rerender(viewer(given, "v", "a", away)),
  };
}

/** Stands for the page's bridge: answers the request for its elements. */
async function answer() {
  const frame = await waitFor(() => {
    const found = document.querySelector("iframe");
    expect(found).not.toBeNull();
    return found!;
  });
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  const surface = await screen.findByRole("application", {
    name: /^Comment on Payment/,
  });
  fireEvent.focus(surface);
  const sent = post.mock.calls.at(-1)![0] as { requestId: number };
  act(() => {
    window.dispatchEvent(
      new MessageEvent("message", {
        source: frame.contentWindow,
        origin,
        data: {
          type: "elements",
          nonce: secret,
          requestId: sent.requestId,
          items: [pay],
        },
      }),
    );
  });
  return { surface, post };
}

/** Comment mode, from the screen's own menu. */
async function comment() {
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More for Payment" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Comment" }));
  // The menu writes about the whole screen; these tests go on to a part.
  fireEvent.keyDown(await screen.findByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
}

/** At the screen, choose the Pay button with the keys and open its box. */
async function boxOnPay() {
  await comment();
  const { surface, post } = await answer();
  fireEvent.keyDown(surface, { key: "Tab" });
  fireEvent.keyDown(surface, { key: "Enter" });
  const box = await screen.findByRole("dialog", {
    name: "Comment on Pay $54.00 button",
  });
  return {
    box,
    post,
    words: within(box).getByRole("textbox", { name: "Comment" }),
  };
}

/** The field, once who answers has been read. */
async function field() {
  await screen.findByRole("button", {
    name: /Choose who answers$/,
  });
  return screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Ask" });
}

const enter = (at: Element) => fireEvent.keyDown(at, { key: "Enter" });

describe("asking in the field on a Design", () => {
  it("takes the first letter typed right after the Design opened", async () => {
    mocked = true;
    backend();
    open(marks());
    const words = await field();
    // Opening from the library leaves the focus on what holds the canvas.
    (document.activeElement as HTMLElement | null)?.blur();
    fireEvent.keyDown(document.body, { key: "M" });
    expect(document.activeElement).toBe(words);
  });

  it("sends the words once, with what was in front of you", async () => {
    const at = backend();
    mocked = true;
    open(marks());
    const words = await field();
    await screen.findByRole("button", { name: /^Sending to Bag page/ });

    fireEvent.change(words, { target: { value: "Make the total bigger" } });
    enter(words);
    enter(words);

    await waitFor(() => expect(words.value).toBe(""));
    expect(at.sent("design_send")).toEqual([
      {
        send: expect.objectContaining({
          discussion_ids: [],
          words: "Make the total bigger",
          chat_id: "maker",
          agent_id: null,
          // A Design of one screen is at that screen, so the words are about it.
          looking: expect.objectContaining({
            spot: expect.objectContaining({
              member: "index.html",
              locator: expect.objectContaining({
                screen: "payment",
                selector: null,
              }),
            }),
          }),
        }),
      },
    ]);
  });

  it("takes a picture along, and keeps it until it has left", async () => {
    const at = backend([], { refuses: 1 });
    mocked = true;
    open(marks());
    const words = await field();
    await screen.findByRole("button", { name: /^Sending to Bag page/ });
    const choose = () =>
      fireEvent.change(screen.getByLabelText("Choose a picture or sketch"), {
        target: { files: [new File(["notes"], "sketch.txt")] },
      });
    const picture = { name: "sketch.txt", dataUrl: expect.any(String) };

    choose();
    const remove = await screen.findByRole("button", {
      name: "Remove sketch.txt",
    });
    // A picture alone does not send.
    expect(words.placeholder).toBe("What should happen with it?");
    enter(words);
    fireEvent.click(remove);
    expect(
      screen.queryByRole("list", { name: "Message attachments" }),
    ).toBeNull();
    choose();
    await screen.findByRole("button", { name: "Remove sketch.txt" });
    fireEvent.change(words, { target: { value: "Make it like this" } });
    await waitFor(() =>
      expect(
        screen.getByRole<HTMLButtonElement>("button", { name: "Send" })
          .disabled,
      ).toBe(false),
    );
    enter(words);

    await screen.findByText(/^Not sent\./);
    expect(words.value).toBe("Make it like this");
    screen.getByRole("button", { name: "Remove sketch.txt" });
    enter(words);

    await waitFor(() => expect(words.value).toBe(""));
    expect(
      screen.queryByRole("list", { name: "Message attachments" }),
    ).toBeNull();
    const [refused, sent] = at.sent("design_send");
    expect(at.sent("design_send")).toHaveLength(2);
    expect(sent).toMatchObject({
      send: { words: "Make it like this", attachments: [picture] },
    });
    // The same Send again is the same request.
    expect(sent).toEqual(refused);
  });

  it("keeps a pasted and a dropped picture while you are away", async () => {
    const at = backend([waits({})]);
    mocked = true;
    open(marks());
    const words = await field();
    const file = (name: string) => new File(["notes"], name);

    fireEvent.paste(words, {
      clipboardData: { files: [file("pasted.txt")], items: [] },
    });
    fireEvent.drop(words, {
      dataTransfer: { files: [file("dropped.txt")], types: ["Files"] },
    });
    await screen.findByRole("button", { name: "Remove pasted.txt" });
    await screen.findByRole("button", { name: "Remove dropped.txt" });
    cleanup();
    open(marks());

    await screen.findByRole("button", { name: "Remove pasted.txt" });
    // Ctrl and Enter on the canvas send what waits, with the field's pictures.
    await screen.findByRole("button", { name: "1 comment" });
    await screen.findByRole("button", { name: /^Sending to Bag page/ });
    fireEvent.keyDown(document.querySelector(".design-viewer")!, {
      key: "Enter",
      ctrlKey: true,
    });

    await waitFor(() =>
      expect(
        screen.queryByRole("list", { name: "Message attachments" }),
      ).toBeNull(),
    );
    expect(at.sent("design_send")).toEqual([
      {
        send: expect.objectContaining({
          discussion_ids: ["w1"],
          attachments: [
            expect.objectContaining({ name: "pasted.txt" }),
            expect.objectContaining({ name: "dropped.txt" }),
          ],
        }),
      },
    ]);
  });

  it("says when a picture is over the limit, and does not send without it", async () => {
    const at = backend();
    mocked = true;
    open(marks());
    const words = await field();
    await screen.findByRole("button", { name: /^Sending to Bag page/ });

    fireEvent.change(words, { target: { value: "Make it like this" } });
    fireEvent.paste(words, {
      clipboardData: {
        files: [new File(["x".repeat(65)], "big.txt")],
        items: [],
      },
    });

    await screen.findByText("Over the 64 B limit");
    enter(words);
    expect(at.sent("design_send")).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Remove big.txt" }));
    // What is typed is kept by Design, and the next test starts with none.
    fireEvent.change(words, { target: { value: "" } });
  });

  it("sends typed words along with what waits", async () => {
    const at = backend([waits({})]);
    mocked = true;
    open(marks());
    const words = await field();
    await screen.findByRole("button", { name: "1 comment" });
    await screen.findByRole("button", { name: /^Sending to Bag page/ });

    fireEvent.change(words, { target: { value: "And say the total" } });
    enter(words);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toEqual({
      send: expect.objectContaining({
        discussion_ids: ["w1"],
        words: "And say the total",
      }),
    });
  });

  it("offers any harness it is told about, and says a new Chat starts", async () => {
    const at = backend();
    mocked = true;
    open(marks());
    const words = await field();

    enter(await screen.findByRole("button", { name: /^Sending to Bag page/ }));
    fireEvent.click(await screen.findByRole("menuitem", { name: /Zed/ }));
    await screen.findByText(
      /Sending starts a new Chat that continues Bag page/,
    );
    fireEvent.change(words, { target: { value: "Try two layouts" } });
    enter(words);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toEqual({
      send: expect.objectContaining({
        chat_id: null,
        harness_id: "zed",
        continues: "maker",
      }),
    });
  });

  it("forgets who was chosen once somebody else made the newest version", async () => {
    const stands: { who?: unknown } = {};
    const at = backend([], stands);
    mocked = true;
    open(marks());
    const words = await field();
    enter(await screen.findByRole("button", { name: /^Sending to Bag page/ }));
    fireEvent.click(await screen.findByRole("menuitem", { name: /Zed/ }));
    await screen.findByRole("button", { name: /^Sending to Zed/ });

    // Another Chat saved a version since; the list is read again when it opens.
    stands.who = {
      ...answerers,
      list: [
        ...answerers.list,
        answerer({
          value: "chat:other",
          kind: "chat",
          name: "Dark theme",
          harness: "codex",
        }),
      ],
      default: "chat:other",
    };
    enter(screen.getByRole("button", { name: /^Sending to Zed/ }));
    await screen.findByRole("button", {
      name: /^Sending to Dark theme/,
      hidden: true,
    });
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    fireEvent.change(words, { target: { value: "Use the same colors" } });
    enter(words);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toEqual({
      send: expect.objectContaining({ chat_id: "other" }),
    });
  });

  it("says why nobody can answer, and keeps the words", async () => {
    const at = backend([], {
      who: {
        ...answerers,
        default: null,
        away: "The original Chat is in Trash.",
      },
    });
    mocked = true;
    open(marks());
    const words = await field();
    await screen.findByText("The original Chat is in Trash");
    screen.getByRole("button", { name: "Choose Agent" });
    // Somebody new is offered, and the field says so before anything goes.
    await screen.findByText(/Sending starts a new Chat/);

    fireEvent.change(words, { target: { value: "Make the total bigger" } });
    expect(at.sent("design_send")).toEqual([]);
    // Words are kept by Design; the next test starts empty.
    fireEvent.change(words, { target: { value: "" } });
  });

  it("asks again when an answer did not finish", async () => {
    const at = backend([], {
      requests: [
        {
          request_id: "r1",
          chat_id: "maker",
          message_id: "m1",
          version_id: "v",
          state: "stopped",
          paused: false,
          result: null,
          waiting_version: null,
          comments: [
            { discussion_id: "d9", reply_entry_id: null, general: false },
          ],
          ask: true,
          again: true,
          answered_by: "Zed",
          harness: "zed",
          agent_id: null,
          answer: null,
        } satisfies DesignRequest,
      ],
    });
    mocked = true;
    open(marks());
    await screen.findByText("Zed did not finish.");
    await screen.findByRole("button", { name: /^Sending to Bag page/ });
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toEqual({
      send: expect.objectContaining({ again: "r1", chat_id: "maker" }),
    });
  });
});

describe("an answer without a new version", () => {
  it("says what the Agent said first, and that nothing was saved", async () => {
    backend([], {
      requests: [
        {
          request_id: "r-same",
          chat_id: "maker",
          message_id: "m1",
          version_id: "v",
          state: "answered",
          paused: false,
          result: null,
          waiting_version: null,
          comments: [
            { discussion_id: "d9", reply_entry_id: "e1", general: true },
          ],
          ask: true,
          again: true,
          answered_by: "Zed",
          harness: "zed",
          agent_id: null,
          answer: "The card fields already have labels. I checked all three.",
        } satisfies DesignRequest,
      ],
    });
    mocked = true;
    open(marks());

    await waitFor(() =>
      expect(
        screen.getAllByRole("status").map((each) => each.textContent?.trim()),
      ).toContain(
        "The card fields already have labels. No new version was saved.",
      ),
    );
  });

  it("leaves a save that waits for the person to its notice", async () => {
    backend([], {
      requests: [
        {
          request_id: "r-same",
          chat_id: "maker",
          message_id: "m1",
          version_id: "v",
          state: "answered",
          paused: false,
          result: null,
          waiting_version: 4,
          comments: [
            { discussion_id: "d9", reply_entry_id: "e1", general: true },
          ],
          ask: true,
          again: true,
          answered_by: "Zed",
          harness: "zed",
          agent_id: null,
          answer: "A newer version was saved first.",
        } satisfies DesignRequest,
      ],
    });
    mocked = true;
    open(marks());

    // The Sends are read with the field, so they are here when it is.
    await field();
    await new Promise((done) => setTimeout(done, 50));
    expect(screen.queryByText(/No new version was saved/)).toBeNull();
  });
});

describe("the field of a narrow canvas", () => {
  it("says in few words what can be done at the open screen", async () => {
    const width = vi
      .spyOn(HTMLElement.prototype, "clientWidth", "get")
      .mockReturnValue(480);
    try {
      open(marks());
      await comment();
      const ask = await field();

      await waitFor(() =>
        expect(ask.placeholder).toBe("Click a part, or ask…"),
      );
    } finally {
      width.mockRestore();
    }
  });
});

describe("comments on a Design", () => {
  it("lets a comment wait beside the part it names, without pressing it", async () => {
    const at = backend();
    mocked = true;
    const given = marks();
    open(given);
    const { post, words } = await boxOnPay();

    fireEvent.change(words, { target: { value: "Make it wider" } });
    fireEvent.keyDown(words, { key: "Enter" });

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(at.sent("design_waiting_keep").at(-1)).toEqual({
      draft: {
        artifact_id: "a",
        version_id: "v",
        discussion_id: null,
        spot: { member: "index.html", locator: place },
        words: "Make it wider",
        note: false,
        revision: 0,
      },
    });
    // The pin stands once what waits is read again.
    await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button. Waits for Send",
    });
    expect(at.sent("design_send")).toEqual([]);
    expect(given.pick).not.toHaveBeenCalled();
    // The page was only asked what stands where.
    expect(
      post.mock.calls.map(([message]) => (message as { type: string }).type),
    ).toEqual(["elements-request"]);
  });

  it("keeps the box on the canvas beside its part in a small window", async () => {
    const before = window.matchMedia;
    window.matchMedia = (query: string) =>
      ({
        matches: query.includes("max-width"),
        addEventListener() {},
        removeEventListener() {},
      }) as unknown as MediaQueryList;
    try {
      open(marks());
      const { box } = await boxOnPay();

      expect(box.closest(".design-canvas")).not.toBeNull();
    } finally {
      window.matchMedia = before;
    }
  });

  it("stands the pin to come beside the part while its first words are written", async () => {
    backend();
    mocked = true;
    open(marks());
    await boxOnPay();

    const pin = screen.getByRole("button", {
      name: "Comment 1 on Pay $54.00 button",
    });
    expect(pin.getAttribute("aria-current")).toBe("true");
  });

  it("marks the pin of the comment being written, once its words are kept", async () => {
    backend();
    mocked = true;
    open(marks());
    const { words } = await boxOnPay();

    fireEvent.change(words, { target: { value: "Make it wider" } });

    const pin = await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button. Waits for Send",
    });
    await waitFor(() => expect(pin.getAttribute("aria-current")).toBe("true"));
  });

  it("lets the notice of a deleted comment leave by itself", async () => {
    const at = backend();
    mocked = true;
    open(marks());
    const { words } = await boxOnPay();

    fireEvent.change(words, { target: { value: "Make it wider" } });
    fireEvent.keyDown(words, { key: "Escape" });
    await waitFor(() => expect(at.sent("design_waiting_keep")).toHaveLength(1));
    fireEvent.click(await screen.findByRole("button", { name: "1 comment" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete comment" }));
    await screen.findByText("Deleted a comment.");

    await waitFor(
      () => expect(screen.queryByText("Deleted a comment.")).toBeNull(),
      { timeout: 10_000 },
    );
  }, 20_000);

  it("keeps the words however the box closes, and undoes the bin", async () => {
    const at = backend();
    mocked = true;
    open(marks());
    const { words } = await boxOnPay();

    fireEvent.change(words, { target: { value: "Make it wider" } });
    fireEvent.keyDown(words, { key: "Escape" });
    await waitFor(() => expect(at.sent("design_waiting_keep")).toHaveLength(1));

    fireEvent.click(await screen.findByRole("button", { name: "1 comment" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete comment" }));
    fireEvent.click(await screen.findByRole("button", { name: "Undo" }));

    await screen.findByRole("button", { name: "1 comment" });
    expect(at.sent("design_waiting_keep")).toHaveLength(2);
  });

  it("opens one list of who answers, the box's or the field's", async () => {
    backend();
    mocked = true;
    open(marks());
    const { box, words } = await boxOnPay();
    fireEvent.change(words, { target: { value: "Make it wider" } });

    const picker = await within(box).findByRole("button", {
      name: /Choose who answers$/,
    });
    picker.focus();
    fireEvent.keyDown(picker, { key: "Enter" });

    await waitFor(() =>
      expect(document.querySelectorAll('[role="menu"]')).toHaveLength(1),
    );
    screen.getByText("Chats about Checkout");

    const note = await screen.findByRole("menuitem", { name: /Only a note/ });
    fireEvent.keyDown(note, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(picker));
    expect(screen.getByRole("textbox", { name: "Comment" })).toBe(words);
    expect(words).toHaveProperty("value", "Make it wider");

    fireEvent.keyDown(picker, { key: "Escape" });
    await waitFor(() => expect(box.isConnected).toBe(false));
  });

  it("gives the wheel to what can scroll, and still zooms from it", async () => {
    backend();
    mocked = true;
    open(marks());
    const asked = await field();
    // False when the canvas took the wheel for itself. With nothing to scroll
    // under the pointer it does.
    expect(fireEvent.wheel(asked, { deltaY: 40 })).toBe(false);
    const { words } = await boxOnPay();
    for (const long of [asked, words]) {
      long.style.overflowY = "auto";
      Object.defineProperty(long, "scrollHeight", { value: 2000 });
      expect(fireEvent.wheel(long, { deltaY: 40 })).toBe(true);
      expect(fireEvent.wheel(long, { deltaY: -40, ctrlKey: true })).toBe(false);
    }
  });

  it("opens the chosen Chat from the end of the field's list", async () => {
    backend();
    mocked = true;
    const requestChat = vi.fn();
    render(
      <TestReads>
        <ChatClientContext.Provider value={chats}>
          <ChatRequestsContext.Provider value={{ requestChat } as never}>
            <PreviewDiscussionContext.Provider
              value={{ onFacts: vi.fn(), marks: marks() }}
            >
              <DesignViewer artifactId="a" versionId="v" member="index.html" />
            </PreviewDiscussionContext.Provider>
          </ChatRequestsContext.Provider>
        </ChatClientContext.Provider>
      </TestReads>,
    );

    fireEvent.keyDown(
      await screen.findByRole("button", { name: /^Sending to Bag page/ }),
      { key: "Enter" },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Open the Chat" }),
    );

    expect(requestChat).toHaveBeenCalledWith({
      kind: "open",
      chatId: "maker",
      retention: "active",
    });
  });

  it("sends every waiting comment together, but no note", async () => {
    const at = backend([
      waits({ discussion_id: "w1" }),
      waits({ discussion_id: "w2", words: "Say the total" }),
      waits({ discussion_id: "n", note: true }),
    ]);
    mocked = true;
    open(marks());

    // The number stands in its own button, not on Send.
    await screen.findByRole("button", { name: "3 comments" });
    const send = screen.getByRole<HTMLButtonElement>("button", {
      name: "Send",
    });
    // Who answers is read first.
    await waitFor(() => expect(send.disabled).toBe(false));
    fireEvent.click(send);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toEqual({
      send: expect.objectContaining({
        artifact_id: "a",
        version_id: "v",
        discussion_ids: ["w1", "w2"],
        chat_id: "maker",
        agent_id: null,
      }),
    });
  });

  it("keeps Design comments waiting while the Chat sends its line comments", async () => {
    const at = backend([waits({})]);
    mocked = true;
    const box = new ComposerDraft(NO_ATTACHMENTS);
    const onSend = vi.fn(async () => {});
    const stops = showBeside(box, {
      chatId: "beside",
      artifactId: "a",
      versionId: "v",
      title: "Checkout",
    });
    const composer = (hasLineComments: boolean) => (
      <TestReads>
        <Composer
          draft={box}
          placeholder="Message"
          hasLineComments={hasLineComments}
          controls={(text, hasAttachments) => ({
            send: "send",
            enabled: text.trim() !== "" || hasAttachments,
          })}
          onSend={onSend}
        />
      </TestReads>
    );
    const { rerender } = render(composer(true));
    const tray = await screen.findByRole("group", {
      name: "Comments on Checkout",
    });
    // The words first, then the part they are about.
    expect(tray.textContent).toContain(`Make it wider ${place.words}`);
    expect(screen.queryByRole("button", { name: /^Send comment/ })).toBeNull();
    const send = screen.getByRole<HTMLButtonElement>("button", {
      name: "Send",
    });
    await waitFor(() => expect(send.disabled).toBe(false));
    fireEvent.click(send);
    await waitFor(() => expect(onSend).toHaveBeenCalledWith("", []));
    expect(at.sent("design_send")).toHaveLength(0);
    expect(tray.textContent).toContain(`Make it wider ${place.words}`);

    rerender(composer(false));
    await waitFor(() => expect(send.disabled).toBe(false));
    fireEvent.click(send);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toEqual({
      send: expect.objectContaining({
        discussion_ids: ["w1"],
        chat_id: "beside",
      }),
    });
    expect(onSend).toHaveBeenCalledTimes(1);
    stops();
  });

  it("takes a returned comment out of the Chat box without deleting its Discussion", async () => {
    const at = backend([waits({})], {
      held: [{ discussion_id: "returned", words: "Keep the address" }],
    });
    mocked = true;
    const box = new ComposerDraft(NO_ATTACHMENTS);
    const stops = showBeside(box, {
      chatId: "beside",
      artifactId: "a",
      versionId: "v",
      title: "Checkout",
    });
    render(
      <TestReads>
        <Composer
          draft={box}
          placeholder="Message"
          controls={(text, hasAttachments) => ({
            send: "send",
            enabled: text.trim() !== "" || hasAttachments,
          })}
          onSend={vi.fn(async () => {})}
        />
      </TestReads>,
    );
    const returned = await screen.findByText("Keep the address");
    const row = returned.closest<HTMLElement>(".chat-notes-row")!;
    fireEvent.click(
      within(row).getByRole("button", { name: "Remove comment" }),
    );
    expect(screen.queryByText("Keep the address")).toBeNull();
    expect(at.sent("design_waiting_delete")).toHaveLength(0);
    const send = screen.getByRole("button", { name: "Send" });
    await waitFor(() => expect(send.matches(":disabled")).toBe(false));
    fireEvent.click(send);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toMatchObject({
      send: { discussion_ids: ["w1"] },
    });
    stops();
  });

  it("lets a click made before the page answered take the part it hit", async () => {
    open(marks());
    await comment();
    const surface = await screen.findByRole("application", {
      name: /^Comment on Payment/,
    });
    const frame = document.querySelector("iframe")!;
    const post = vi.spyOn(frame.contentWindow!, "postMessage");
    fireEvent.pointerDown(surface, { button: 0, clientX: 100, clientY: 580 });
    fireEvent.pointerUp(surface, { clientX: 100, clientY: 580 });
    expect(screen.queryByRole("dialog")).toBeNull();
    const sent = post.mock.calls.at(-1)![0] as { requestId: number };
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", {
          source: frame.contentWindow,
          origin,
          data: {
            type: "elements",
            nonce: secret,
            requestId: sent.requestId,
            items: [pay],
          },
        }),
      );
    });
    await screen.findByRole("dialog", {
      name: "Comment on Pay $54.00 button",
    });
  });

  it("takes the whole screen where the page never answers", async () => {
    open(marks());
    await comment();
    const surface = await screen.findByRole("application", {
      name: /^Comment on Payment/,
    });
    fireEvent.pointerDown(surface, { button: 0, clientX: 100, clientY: 580 });
    fireEvent.pointerUp(surface, { clientX: 100, clientY: 580 });
    await screen.findByRole(
      "dialog",
      { name: "Comment on Whole screen" },
      { timeout: 2_000 },
    );
  });

  it.each(["Enter", "Escape"])(
    "gives the keys back to the open screen when %s closes the box",
    async (key) => {
      open(marks());
      const { words } = await boxOnPay();
      fireEvent.change(words, { target: { value: "Wider" } });
      fireEvent.keyDown(words, { key });
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      const surface = screen.getByRole("application", { name: /^Comment on/ });
      await waitFor(() => expect(document.activeElement).toBe(surface));
    },
  );

  it("closes the box before it leaves the screen, also with Escape on the screen", async () => {
    open(marks());
    await boxOnPay();
    const surface = screen.getByRole("application", { name: /^Comment on/ });
    fireEvent.keyDown(surface, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    screen.getByRole("application", { name: /^Comment on Payment/ });
  });

  it("leaves comment mode with Escape and stays, then goes back with the next", async () => {
    open(marks());
    await comment();
    fireEvent.keyDown(
      await screen.findByRole("application", { name: /^Comment on/ }),
      { key: "Escape" },
    );

    const page = screen.getByRole("button", { name: "Payment" });
    await waitFor(() => expect(document.activeElement).toBe(page));
    screen.getByRole("application", { name: /^Comment on/ });

    fireEvent.keyDown(page, { key: "Escape" });
    await waitFor(() =>
      expect(
        screen.queryByRole("application", { name: /^Comment on/ }),
      ).toBeNull(),
    );
    expect(document.activeElement).toBe(page);
  });

  it("draws a screen with pins above the ones that follow it", async () => {
    const two = {
      ...design,
      screens: ["payment", "receipt"].map((id) => ({
        ...design.screens[0]!,
        id,
        title: id,
        destination: { file: "index.html", query: "", hash: id },
      })),
    };
    mockIPC((command) => {
      if (command === "artifact_design")
        return { status: "ready", design: two };
      if (command === "open_artifact_preview") return session;
      if (command === "design_waiting") return [];
      return null;
    });
    mocked = true;
    open(marks({ pins: [sentPin("one", "Wider")] }));
    await screen.findByRole("button", { name: /^Comment 1 on/ });
    const layer = (id: string) =>
      Number(
        document.querySelector<HTMLElement>(
          `.react-flow__node[data-id="${id}"]`,
        )!.style.zIndex,
      );
    expect(layer("payment")).toBeGreaterThan(layer("receipt"));
  });

  it("names each pin for a screen reader and marks its screen", async () => {
    const given = marks({
      pins: [
        {
          id: "d1",
          number: 1,
          count: 2,
          current: false,
          locator: {
            kind: "design",
            screen: "payment",
            state: null,
            flow: null,
            step: null,
            title: "Payment",
            selector: pay.selector,
            words: pay.words,
            control: true,
            x: 8000,
            y: 9200,
            width: 0,
            height: 0,
          },
        },
      ],
    });
    open(given);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00, 2 open",
      }),
    );
    // The thread opens beside the part, not the panel.
    await screen.findByRole("dialog", { name: "Comment on Pay $54.00" });
    expect(given.open).not.toHaveBeenCalled();
    screen.getByLabelText("2 open comments");
  });

  it("marks an area by dragging on the open screen, and Escape ends the drag", async () => {
    open(marks());
    await comment();
    const { surface } = await answer();
    const drag = (to: number) => {
      fireEvent.pointerDown(surface, { button: 0, clientX: 20, clientY: 300 });
      fireEvent.pointerMove(surface, { clientX: to, clientY: to + 280 });
    };

    drag(200);
    fireEvent.keyDown(surface, { key: "Escape" });
    fireEvent.pointerUp(surface, { clientX: 200, clientY: 480 });
    expect(screen.queryByRole("dialog")).toBeNull();

    drag(200);
    fireEvent.pointerUp(surface, { clientX: 200, clientY: 480 });
    await screen.findByRole("dialog", { name: "Comment on Area" });
  });

  it("answers from the thread beside a sent pin, and the reply waits", async () => {
    const at = backend();
    mocked = true;
    const given = marks({ pins: [sentPin("d1", "This button is too small.")] });
    open(given);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00 button",
      }),
    );
    const box = await screen.findByRole("dialog", {
      name: "Comment on Pay $54.00 button",
    });
    await within(box).findByText("It is now full width.");
    expect(within(box).queryByRole("button", { name: "Add" })).toBeNull();

    const reply = await within(box).findByRole("textbox", { name: "Reply" });
    fireEvent.change(reply, { target: { value: "Say the total too" } });
    fireEvent.keyDown(reply, { key: "Enter" });

    await waitFor(() =>
      expect(at.sent("design_waiting_keep").at(-1)).toEqual({
        draft: expect.objectContaining({
          discussion_id: "d1",
          spot: null,
          words: "Say the total too",
        }),
      }),
    );
    expect(given.open).not.toHaveBeenCalled();
    expect(at.sent("design_send")).toEqual([]);
  });

  it("stands pins that would cover each other as one, and lists their comments", async () => {
    mocked = true;
    backend([
      waits({ discussion_id: "w1", words: "Make it wider" }),
      waits({ discussion_id: "w2", words: "Say the total" }),
    ]);
    open(marks());
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00 button, 2 open. Waits for Send",
      }),
    );
    const list = await screen.findByRole("region", {
      name: "2 comments on Pay $54.00 button",
    });
    fireEvent.click(
      within(list).getByRole("button", { name: /Say the total/ }),
    );
    const box = await screen.findByRole("dialog", {
      name: "Comment on Pay $54.00 button",
    });
    expect(
      within(box).getByRole<HTMLTextAreaElement>("textbox", { name: "Comment" })
        .value,
    ).toBe("Say the total");
  });

  it("counts two comments on one part in one pin, beside a new one's number", async () => {
    mocked = true;
    // The second thread is an earlier version's, moved onto the same part.
    backend(
      [
        waits({
          discussion_id: "w1",
          // Far enough from the button that the two pins do not stand as one.
          locator: { ...place, selector: "h1", y: 1000 },
        }),
      ],
      // The third is resolved or elsewhere: its number stays taken.
      { numbers: { d1: 1, d2: 2, w1: 4 } },
    );
    open(
      marks({
        pins: [
          sentPin("d1", "Make it wider"),
          { ...sentPin("d2", "Say the total"), number: 2 },
        ],
      }),
    );
    await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button, 2 open",
    });
    // Resolved and earlier places keep their numbers, so a new one counts on.
    await screen.findByRole("button", {
      name: "Comment 4 on Pay $54.00 button. Waits for Send",
    });
  });

  it("keeps a sent comment's pin until its Discussion is listed", async () => {
    mocked = true;
    const at = backend([waits({})], { takes: true });
    const { marked } = open(marks());
    const waiting = {
      name: "Comment 1 on Pay $54.00 button. Waits for Send",
    };
    await screen.findByRole("button", waiting);
    const reads = at.sent("design_waiting").length;

    fireEvent.click(await screen.findByRole("button", { name: "Send" }));

    // It waits no more and is not listed yet: its pin stands as it was.
    await waitFor(() =>
      expect(at.sent("design_waiting").length).toBeGreaterThan(reads + 1),
    );
    await act(async () => {});
    screen.getByRole("button", waiting);
    // Listed: the same pin, filled.
    marked(marks({ pins: [sentPin("w1", "Make it wider")] }));
    await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button",
    });
    expect(screen.queryByRole("button", waiting)).toBeNull();
  });

  it("sends the newest words of an open box with the field's Send, and closes the box", async () => {
    mocked = true;
    const at = backend([waits({})], { takes: true });
    open(marks());
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00 button. Waits for Send",
      }),
    );
    const box = await screen.findByRole("dialog");
    // Typed a moment ago, not kept yet.
    fireEvent.change(within(box).getByRole("textbox"), {
      target: { value: "Make it full width" },
    });
    const field = screen.getByRole("textbox", { name: "Ask" }).closest("form")!;
    const send = within(field).getByRole("button", { name: "Send" });
    await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
    fireEvent.click(send);

    // It is gone with the words it had, so a second press cannot send it again.
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const order = at.calls
      .map(([command]) => command)
      .filter((command) =>
        ["design_waiting_keep", "design_send"].includes(command),
      );
    expect(order).toEqual(["design_waiting_keep", "design_send"]);
    expect(at.sent("design_waiting_keep")[0]).toMatchObject({
      draft: { words: "Make it full width" },
    });
  });

  it("draws the pin of a comment that came back as one that waits", async () => {
    mocked = true;
    backend([], { held: [{ discussion_id: "d1", words: "Make it wider" }] });
    open(marks({ pins: [sentPin("d1", "Make it wider")] }));

    const pin = await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button. Waits for Send",
    });
    expect(pin.hasAttribute("data-waits")).toBe(true);
  });

  it("takes a comment that came back along also while a note waits on it", async () => {
    mocked = true;
    const at = backend(
      [waits({ discussion_id: "d1", reply: true, note: true })],
      { held: [{ discussion_id: "d1", words: "Make it wider" }] },
    );
    open(marks({ pins: [sentPin("d1", "Make it wider")] }));
    const field = (await screen.findByRole("textbox", { name: "Ask" })).closest(
      "form",
    )!;
    const send = within(field).getByRole("button", { name: "Send" });
    await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
    fireEvent.click(send);

    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toMatchObject({
      send: { discussion_ids: ["d1"] },
    });
  });

  it("shows no waiting pin on an earlier version", async () => {
    mocked = true;
    const at = backend([waits({})]);
    open(marks(), true);
    await screen.findByRole("button", { name: "More for Payment" });
    await waitFor(() => expect(at.sent("design_waiting")).not.toHaveLength(0));
    expect(
      screen.queryByRole("button", { name: /Waits for Send$/ }),
    ).toBeNull();
  });

  it("says in the box that a note is not sent", async () => {
    mocked = true;
    backend([waits({ note: true })]);
    open(marks());
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00 button. Waits for Send",
      }),
    );
    const box = await screen.findByRole("dialog");
    within(box).getByText("Nobody answers. It stays on the design.");
    expect(within(box).queryByRole("button", { name: /^Send/ })).toBeNull();
  });
});

/** What the Chat that made the Design asks about the Pay button. */
/** A Send that carries `d1`, as the Workspace tells it. */
const request = (patch: Partial<DesignRequest> = {}): DesignRequest => ({
  request_id: "send",
  chat_id: "maker",
  message_id: "m",
  version_id: "v",
  state: "answered",
  paused: false,
  result: null,
  waiting_version: null,
  comments: [{ discussion_id: "d1", reply_entry_id: "e2", general: false }],
  ask: false,
  again: true,
  answered_by: "Codex",
  harness: "codex",
  agent_id: null,
  answer: null,
  ...patch,
});

describe("a comment somebody works on", () => {
  it("keeps the turning ring until the turn ends, also with a reply", async () => {
    mocked = true;
    backend([], { requests: [request({ state: "working" })] });
    open(marks({ pins: [sentPin("d1", "This button is too small.")] }));
    const pin = await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button",
    });
    await waitFor(() => expect(pin.hasAttribute("data-with")).toBe(true));
    expect(pin.hasAttribute("data-fresh")).toBe(false);
  });

  it("marks the reply as unread once the turn is over", async () => {
    mocked = true;
    backend([], { requests: [request()] });
    open(marks({ pins: [sentPin("d1", "This button is too small.")] }));
    const pin = await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button",
    });
    await waitFor(() => expect(pin.hasAttribute("data-fresh")).toBe(true));
    expect(pin.hasAttribute("data-with")).toBe(false);
  });
});

describe("an opened comment that was answered", () => {
  it.each([
    ["v", null],
    ["later", "Answered in v4"],
  ])(
    "names the version only when it is not the one on screen (%s)",
    async (id, said) => {
      mocked = true;
      backend([], {
        requests: [request({ result: { version_id: id, number: 4 } })],
      });
      open(marks({ pins: [sentPin("d1", "This button is too small.")] }));
      fireEvent.click(
        await screen.findByRole("button", {
          name: "Comment 1 on Pay $54.00 button",
        }),
      );

      const box = await screen.findByRole("dialog");
      await within(box).findByRole("textbox", { name: "Reply" });
      await waitFor(() =>
        expect(within(box).queryByText(/^Answered/)?.textContent ?? null).toBe(
          said,
        ),
      );
    },
  );
});

describe("a comment the conversation leads to", () => {
  it("opens its box once, also when the canvas is drawn again", async () => {
    mocked = true;
    backend([], { requests: [request()] });
    const given = marks({
      pins: [sentPin("d1", "This button is too small.")],
    });
    const onAsked = vi.fn();
    // As the Discussion does: what was opened is forgotten.
    function Conversation({ drawing }: { drawing: number }) {
      const [ask, setAsk] = useState<{ id: string; n: number } | undefined>({
        id: "d1",
        n: 1,
      });
      return (
        <PreviewDiscussionContext.Provider
          value={{
            onFacts: vi.fn(),
            marks: given,
            ...(ask && { ask }),
            onAsked: () => {
              onAsked();
              setAsk(undefined);
            },
          }}
        >
          <DesignViewer
            key={drawing}
            artifactId="a"
            versionId="v"
            member="index.html"
          />
        </PreviewDiscussionContext.Provider>
      );
    }
    const drawn = (drawing: number) => (
      <TestReads>
        <ChatClientContext.Provider value={chats}>
          <Conversation drawing={drawing} />
        </ChatClientContext.Provider>
      </TestReads>
    );
    const { rerender } = render(drawn(1));

    await screen.findByRole("dialog");
    expect(onAsked).toHaveBeenCalledTimes(1);

    rerender(drawn(2));
    await screen.findByRole("button", {
      name: "Comment 1 on Pay $54.00 button",
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(onAsked).toHaveBeenCalledTimes(1);
  });
});

describe("what waits, in the Discussion", () => {
  it("stands as rows above the words, without the chip that counts them", async () => {
    backend([waits({ discussion_id: "w1", words: "Say the total" })]);
    mocked = true;
    const panel = document.createElement("div");
    document.body.append(panel);
    render(
      <TestReads>
        <ChatClientContext.Provider value={chats}>
          <PreviewDiscussionContext.Provider
            value={{ onFacts: vi.fn(), marks: marks(), fieldPlace: panel }}
          >
            <DesignViewer artifactId="a" versionId="v" member="index.html" />
          </PreviewDiscussionContext.Provider>
        </ChatClientContext.Provider>
      </TestReads>,
    );

    const rows = await within(panel).findByRole("list", {
      name: "Waiting comments",
    });
    within(rows).getByRole("button", { name: /^Say the total/ });
    within(rows).getByRole("button", { name: "Delete comment" });
    expect(
      within(panel).queryByRole("button", { name: "1 comment" }),
    ).toBeNull();
    panel.remove();
  });
});

describe("the field when the Discussion closes", () => {
  it.each([
    ["you were writing", true],
    ["you had left it", false],
  ])("keeps the keys only if %s", async (_, writing) => {
    backend();
    mocked = true;
    const given = marks();
    const panel = document.createElement("div");
    document.body.append(panel);
    const drawn = (fieldPlace: HTMLElement | null) => (
      <TestReads>
        <ChatClientContext.Provider value={chats}>
          <PreviewDiscussionContext.Provider
            value={{ onFacts: vi.fn(), marks: given, fieldPlace }}
          >
            <DesignViewer artifactId="a" versionId="v" member="index.html" />
          </PreviewDiscussionContext.Provider>
        </ChatClientContext.Provider>
      </TestReads>
    );
    const { rerender } = render(drawn(null));
    const words = await screen.findByRole("textbox", { name: "Ask" });
    words.focus();

    // Opening it puts you in the field, at its end.
    rerender(drawn(panel));
    if (!writing) fireEvent.pointerDown(document.body);
    (document.activeElement as HTMLElement).blur();
    rerender(drawn(null));

    expect(document.activeElement === words).toBe(writing);
    panel.remove();
  });
});

describe("a comment with no pin on the version looked at", () => {
  function lead(screen: string) {
    mocked = true;
    backend([], { requests: [] });
    const onMissing = vi.fn();
    render(
      <TestReads>
        <ChatClientContext.Provider value={chats}>
          <PreviewDiscussionContext.Provider
            value={{
              onFacts: vi.fn(),
              marks: marks(),
              ask: {
                // Where a comment was found is kept between tests: one each.
                id: screen === "gone" ? "lost" : "done",
                n: 1,
                at: {
                  on: "v",
                  versionId: "earlier",
                  // An area has no part to look for: it stays with its screen.
                  locator: { ...place, screen, selector: null } as never,
                },
              },
              onMissing,
            }}
          >
            <DesignViewer artifactId="a" versionId="v" member="index.html" />
          </PreviewDiscussionContext.Provider>
        </ChatClientContext.Provider>
      </TestReads>,
    );
    return onMissing;
  }

  it("opens here when its part is here", async () => {
    const onMissing = lead("payment");
    await screen.findByRole("dialog");
    expect(onMissing).not.toHaveBeenCalled();
  });

  it("says so when its screen is gone", async () => {
    const onMissing = lead("gone");
    await waitFor(() => expect(onMissing).toHaveBeenCalledWith(1));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

const question = {
  discussion_id: "q1",
  artifact_id: "a",
  title: "Checkout",
  question: "Should Payment show the total?",
  answers: ["Yes, add it", "No, leave it"],
  asked_by: "Codex",
  asked_at: "2027-01-01T08:00:00Z",
  open: true,
  pinned: {
    revision_id: null,
    payload_id: null,
    filename: "index.html",
    locator: place,
    artifact: { version_id: "v", member: "index.html" },
  },
  chat_id: "maker",
  agent_id: null,
};

describe("a design question", () => {
  const asking = () => {
    mocked = true;
    return backend([], { questions: [question] });
  };

  it("leaves the question on its own when it was the only response to an Ask", async () => {
    mocked = true;
    backend([], {
      questions: [question],
      requests: [
        {
          request_id: "r-question",
          chat_id: "maker",
          message_id: "m1",
          version_id: "v",
          state: "answered",
          paused: false,
          result: { number: null, version_id: null },
          waiting_version: null,
          comments: [],
          ask: true,
          again: false,
          answered_by: "Codex",
          harness: "codex",
          agent_id: null,
          answer: null,
        } satisfies DesignRequest,
      ],
    });
    open(marks());
    await screen.findByRole("button", { name: "Yes, add it" });
    expect(
      screen.queryByText(/No new version was saved|did not finish/),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("is answered by one of its ready answers above the field", async () => {
    const at = asking();
    open(marks());
    const yes = await screen.findByRole("button", { name: "Yes, add it" });
    // Pressed with the keyboard: its button leaves with the question.
    yes.focus();
    fireEvent.click(yes);
    expect(document.activeElement).toBe(
      screen.getByRole("textbox", { name: "Ask" }),
    );
    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toMatchObject({
      send: {
        answers: "q1",
        words: "Yes, add it",
        chat_id: "maker",
        discussion_ids: [],
      },
    });
  });

  it("takes words with no place as its answer", async () => {
    const at = asking();
    open(marks());
    const field = await screen.findByRole("textbox", { name: "Ask" });
    await waitFor(() =>
      expect(field.getAttribute("placeholder")).toBe(
        "Answer Codex, or ask for something else…",
      ),
    );
    fireEvent.change(field, { target: { value: "Only on a phone" } });
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toMatchObject({
      send: { answers: "q1", words: "Only on a phone" },
    });
  });

  it("stays open when someone else is chosen: the words are a new request", async () => {
    localStorage.setItem(
      "ticketd.design-who.a",
      JSON.stringify({ value: "harness:zed", usual: "chat:maker" }),
    );
    const at = asking();
    open(marks());
    await screen.findByRole("button", { name: "Yes, add it" });
    const field = screen.getByRole("textbox", { name: "Ask" });
    fireEvent.change(field, { target: { value: "Draw a second screen" } });
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    const sent = at.sent("design_send")[0]!.send as Record<string, unknown>;
    expect(sent.answers).toBeUndefined();
    expect(sent.harness_id).toBe("zed");
  });

  it("stands in the Chat that asked, and the number keys answer it", async () => {
    const at = asking();
    render(
      <TestReads>
        <ComposerDesignComments
          design={{
            chatId: "maker",
            artifactId: "a",
            versionId: "v",
            title: "Checkout",
          }}
          box={new ComposerDraft(NO_ATTACHMENTS)}
        />
      </TestReads>,
    );
    const card = await screen.findByRole("group", {
      name: "Should Payment show the total?",
    });
    await waitFor(() =>
      expect(
        within(card).getByRole("button", { name: /No, leave it/ }),
      ).toHaveProperty("disabled", false),
    );
    fireEvent.keyDown(card, { key: "2" });
    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    expect(at.sent("design_send")[0]).toMatchObject({
      send: { answers: "q1", words: "No, leave it", chat_id: "maker" },
    });
  });

  it("puts the keys in the Design field after answering from a pin", async () => {
    const at = asking();
    open(marks({ pins: [sentPin("q1", question.question)] }));
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Codex asks about Pay $54.00 button",
      }),
    );
    const box = await screen.findByRole("dialog", {
      name: "Comment on Pay $54.00 button",
    });
    const answer = await within(box).findByRole("textbox", {
      name: "Your answer",
    });
    expect(document.activeElement).toBe(answer);
    fireEvent.change(answer, { target: { value: "Only on a phone" } });
    fireEvent.keyDown(answer, { key: "Enter" });

    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("textbox", { name: "Ask" }),
      ),
    );
    expect(at.sent("design_send")[0]).toMatchObject({
      send: { answers: "q1", words: "Only on a phone" },
    });
  });

  it("shows the time at a pin in the same compact form as Discussion", async () => {
    const at = new Date(Date.now() - 4 * 60_000).toISOString();
    mocked = true;
    backend([], { questions: [question], threadAt: at });
    open(marks({ pins: [sentPin("q1", question.question)] }));
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Codex asks about Pay $54.00 button",
      }),
    );
    const box = await screen.findByRole("dialog", {
      name: "Comment on Pay $54.00 button",
    });
    const time = await within(box).findByText("4m");
    expect(time.getAttribute("datetime")).toBe(at);
  });

  it("opens a question about the whole screen without drawing a part outline", async () => {
    mocked = true;
    const whole = {
      ...place,
      selector: "",
      words: "Payment",
      control: false,
      width: 0,
      height: 0,
    } as typeof question.pinned.locator;
    backend([], {
      questions: [
        { ...question, pinned: { ...question.pinned, locator: whole } },
      ],
    });
    open(
      marks({
        pins: [
          { ...sentPin("q1", question.question), locator: whole as never },
        ],
      }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Codex asks about Payment" }),
    );
    await screen.findByRole("dialog");
    expect(document.querySelector(".design-outline")).toBeNull();
  });

  it("marks its spot with the asker's mark, not a number", async () => {
    asking();
    open(marks({ pins: [sentPin("q1", question.question)] }));
    const pin = await screen.findByRole("button", {
      name: "Codex asks about Pay $54.00 button",
    });
    expect(pin.textContent).not.toContain("1");
  });
});

describe("a comment on an earlier version", () => {
  it("shows where to move a comment in the field and lets you cancel", async () => {
    backend();
    const cancel = vi.fn();
    open(marks({ relocating: true, cancel }));
    const instruction = await screen.findByText(
      "Select a spot on this version. Esc cancels.",
    );
    const line = instruction.closest<HTMLElement>(".design-line")!;
    expect(line.closest(".design-field-host")).toBeTruthy();
    fireEvent.click(within(line).getByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalledOnce();
  });

  it("is moved by hand to the newest version from its box", async () => {
    mocked = true;
    backend();
    const run = vi.fn<(id: string) => void>();
    render(
      <TestReads>
        <ChatClientContext.Provider value={chats}>
          <PreviewDiscussionContext.Provider
            value={{
              onFacts: vi.fn(),
              marks: marks({
                pins: [sentPin("d1", "This button is too small.")],
              }),
              moveTo: { number: 4, run },
            }}
          >
            <DesignViewer
              artifactId="a"
              versionId="v"
              member="index.html"
              old
            />
          </PreviewDiscussionContext.Provider>
        </ChatClientContext.Provider>
      </TestReads>,
    );
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00 button",
      }),
    );

    fireEvent.click(await screen.findByRole("button", { name: "Move to v4…" }));

    expect(run).toHaveBeenCalledWith("d1");
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("a key belongs to the canvas it was pressed on", () => {
  const ctrlEnter = (at: Element) =>
    fireEvent.keyDown(at, { key: "Enter", ctrlKey: true });

  it("sends nothing of a Design from another canvas, or while it is out of sight", async () => {
    const at = backend([waits({})]);
    mocked = true;
    const shown = open(marks());
    await screen.findByRole("button", { name: "1 comment" });
    await screen.findByRole("button", { name: /^Sending to Bag page/ });
    const mine = document.querySelector(".design-viewer")!;
    const other = document.body.appendChild(document.createElement("div"));
    other.className = "design-viewer";

    ctrlEnter(other);
    mine.parentElement!.setAttribute("hidden", "");
    ctrlEnter(mine);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(at.sent("design_send")).toEqual([]);

    mine.parentElement!.removeAttribute("hidden");
    // Also a view the app keeps mounted and says is not seen.
    shown.putAway(true);
    ctrlEnter(mine);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(at.sent("design_send")).toEqual([]);

    shown.putAway(false);
    ctrlEnter(mine);
    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));
    other.remove();
  });
});

describe("a version that arrives while you write", () => {
  /** Until the canvas draws it: the new version is read after a short rest. */
  async function drawn(at: ReturnType<typeof backend>) {
    await waitFor(() =>
      expect(JSON.stringify(at.sent("open_artifact_preview"))).toContain('"w"'),
    );
    await new Promise((resolve) => setTimeout(resolve, 50));
  }

  it("leaves the comment box you write in, for the version you began on", async () => {
    const at = backend();
    mocked = true;
    const { arrives } = open(marks());
    const { words } = await boxOnPay();
    fireEvent.change(words, { target: { value: "Make it" } });

    arrives("w");
    await drawn(at);

    const box = screen.getByRole("dialog", {
      name: "Comment on Pay $54.00 button",
    });
    const still = within(box).getByRole<HTMLTextAreaElement>("textbox", {
      name: "Comment",
    });
    expect(still.value).toBe("Make it");
    expect(document.activeElement).toBe(still);
    enter(still);
    await waitFor(() =>
      expect(at.sent("design_waiting_keep").at(-1)).toEqual({
        draft: expect.objectContaining({ version_id: "v", words: "Make it" }),
      }),
    );
  });

  it("does not follow you to another Design, and keeps the words", async () => {
    const at = backend();
    mocked = true;
    const { turnsTo } = open(marks());
    const { words } = await boxOnPay();
    fireEvent.change(words, { target: { value: "Make it" } });

    turnsTo("b");

    await waitFor(() =>
      expect(JSON.stringify(at.sent("open_artifact_preview"))).toContain('"b"'),
    );
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(
      screen.queryByRole("dialog", { name: /^Comment on Pay/ }),
    ).toBeNull();
    await waitFor(() =>
      expect(at.sent("design_waiting_keep").at(-1)).toEqual({
        draft: expect.objectContaining({ artifact_id: "a", words: "Make it" }),
      }),
    );
  });

  it("leaves a reply you started, also with the keys elsewhere", async () => {
    const at = backend();
    mocked = true;
    const { arrives } = open(
      marks({ pins: [sentPin("d1", "This button is too small.")] }),
    );
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Comment 1 on Pay $54.00 button",
      }),
    );
    const reply = await screen.findByRole<HTMLTextAreaElement>("textbox", {
      name: "Reply",
    });
    fireEvent.change(reply, { target: { value: "Say the total" } });
    reply.blur();

    arrives("w");
    await drawn(at);

    expect(
      screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Reply" }).value,
    ).toBe("Say the total");
  });

  it("closes a box nobody writes in", async () => {
    const at = backend();
    mocked = true;
    const { arrives } = open(marks());
    const { words } = await boxOnPay();
    words.blur();

    arrives("w");
    await drawn(at);

    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("the Chat's box beside a Design, holding more than words", () => {
  const recipient = {
    id: "agent",
    name: "Mara",
    handle: "mara",
    avatar: "",
  };
  /** The box with one comment waiting, and what its ordinary Send reaches. */
  async function beside(queues = false) {
    const at = backend([waits({})]);
    mocked = true;
    const box = new ComposerDraft(NO_ATTACHMENTS);
    const onSend = vi.fn(async () => {});
    const stops = showBeside(box, {
      chatId: "beside",
      artifactId: "a",
      versionId: "v",
      title: "Checkout",
    });
    render(
      <TestReads>
        <Composer
          draft={box}
          placeholder="Message"
          controls={(text, hasAttachments) => ({
            send: queues ? "queue" : "send",
            enabled: text.trim() !== "" || hasAttachments,
            ...(queues && { queues: true, steers: true }),
          })}
          onSend={onSend}
          onQueue={async () => {}}
        />
      </TestReads>,
    );
    await screen.findByRole("group", { name: "Comments on Checkout" });
    // The comments take the Send once who answers has been read.
    await waitFor(() =>
      expect(
        screen.getByRole<HTMLButtonElement>("button", {
          name: queues ? "Queue" : "Send",
        }).disabled,
      ).toBe(false),
    );
    await new Promise((resolve) => setTimeout(resolve, 20));
    const type = (words: string) => act(() => void box.setText(words, []));
    const press = (init: Record<string, unknown> = {}) =>
      fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter", ...init });
    return { at, box, onSend, type, press, stops };
  }

  it("goes to the chosen Agent as it would without comments", async () => {
    const { at, box, onSend, type, press, stops } = await beside();
    act(() => box.setRecipient(recipient));
    type("Ask Mara first");
    press();

    await waitFor(() => expect(onSend).toHaveBeenCalled());
    expect(at.sent("design_send")).toEqual([]);
    // The comment still waits above the box.
    screen.getByRole("group", { name: "Comments on Checkout" });
    stops();
  });

  it("steers with its words, and leaves the comments", async () => {
    const { at, onSend, type, press, stops } = await beside(true);
    type("Stop at the total");
    press({ ctrlKey: true });

    await waitFor(() => expect(onSend).toHaveBeenCalled());
    expect(at.sent("design_send")).toEqual([]);
    stops();
  });
});

describe("an earlier version sends nothing", () => {
  it("keeps what waits when Ctrl and Enter are pressed on it", async () => {
    const at = backend([waits({})]);
    mocked = true;
    open(marks(), true);
    const canvas = await waitFor(() => {
      const found = document.querySelector(".design-viewer iframe");
      expect(found).not.toBeNull();
      return found!.closest(".design-viewer")!;
    });
    await waitFor(() => expect(at.sent("design_answerers")).not.toEqual([]));
    await waitFor(() => expect(at.sent("design_waiting")).not.toEqual([]));
    await new Promise((resolve) => setTimeout(resolve, 20));

    fireEvent.keyDown(canvas, { key: "Enter", ctrlKey: true });
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(at.sent("design_send")).toEqual([]);
  });
});

describe("a Send that is still on its way", () => {
  it("sends once, and its words are gone from a field opened meanwhile", async () => {
    let leave = () => {};
    const at = backend([], {
      leaves: new Promise<void>((resolve) => (leave = resolve)),
    });
    mocked = true;
    open(marks());
    const words = await field();
    await screen.findByRole("button", { name: /^Sending to Bag page/ });
    fireEvent.change(words, { target: { value: "Make the total bigger" } });
    enter(words);
    await waitFor(() => expect(at.sent("design_send")).toHaveLength(1));

    cleanup();
    open(marks());
    const again = await field();
    await screen.findByRole("button", { name: /^Sending to Bag page/ });
    enter(again);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(at.sent("design_send")).toHaveLength(1);

    await act(async () => leave());
    await waitFor(() => expect(again.value).toBe(""));
  });
});
