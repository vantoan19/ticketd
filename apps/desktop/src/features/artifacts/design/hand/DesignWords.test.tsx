// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { DesignWorkJob } from "@/lib/api/design-work";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  PreviewDiscussionContext,
  type PlaceMarks,
} from "../../preview-discussion";
import { DesignViewer } from "../DesignViewer";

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

afterEach(() => {
  cleanup();
  clearMocks();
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
      destination: { file: "index.html", query: "", hash: "" },
    },
  ],
  states: [],
  flows: [],
};
const BUTTON = "body > button:nth-of-type(1)";

/** The desktop: one draft, and what core says about the words asked of it. */
function backend({
  words = {
    status: "editable",
    file: "index.html",
    digest: "d",
    also: [],
  } as object,
  choices = [] as object[],
  steps = [] as object[][],
  /** An Agent's work on the Design, once it has handed a screen over. */
  handed = { jobs: [] as DesignWorkJob[] },
  /** What a Send is refused with. */
  refusal = undefined as string | undefined,
} = {}) {
  const kept = [...steps];
  let open = choices;
  const calls: [string, Record<string, unknown>][] = [];
  const hand = () =>
    kept.length || open.length
      ? {
          artifact_id: "a",
          version_id: "v",
          version_number: 4,
          carried_from: open.length ? 3 : null,
          choices: open,
          by: "Codex",
          was: { c: "Pay" },
          buttons: ["c"],
          steps: [...kept],
          redo: false,
        }
      : null;
  mockIPC((command, input) => {
    const given = (input ?? {}) as Record<string, unknown>;
    calls.push([command, given]);
    if (command === "artifact_design") return { status: "ready", design };
    if (command === "open_artifact_preview") return session;
    if (command === "design_words") return words;
    if (command === "design_hand") return hand();
    if (command === "design_hand_keep") {
      kept.push(given.edits as object[]);
      return hand();
    }
    if (command === "design_hand_decide") {
      open = [];
      return hand();
    }
    if (command === "design_work") return handed;
    if (command === "artifact_attempt")
      return {
        id: "attempt",
        artifact_id: "a",
        artifact_type: "design",
        title: "Checkout",
        number: 5,
        starting_version_id: "v",
        state: "writing",
        reason: null,
        error: null,
        error_code: null,
        note: null,
        agent: null,
        chat_id: "c",
        started_at: "2027-01-01T10:00:00.000Z",
        last_activity_at: "2027-01-01T10:00:00.000Z",
        planned: 1,
        done: 1,
        unit: null,
        missing: [],
        version_id: null,
        chat: null,
        files: [],
        parts: [
          { screen: design.screens[0], delivered: true, files: ["index.html"] },
        ],
        design,
      };
    if (command === "open_artifact_attempt_preview")
      return { ...session, token: "b".repeat(64) };
    if (command === "design_waiting") return [];
    if (command === "design_requests")
      return {
        requests: [],
        maker: { chat_id: "maker", title: null },
        at_work: false,
        held: [],
      };
    if (command === "agent_list") return [];
    if (command === "design_answerers")
      return {
        list: [
          {
            value: "chat:c",
            kind: "chat",
            name: "Codex",
            about: "",
            harness: "codex",
            agent_id: null,
            uses: null,
            off: null,
          },
        ],
        default: "chat:c",
        continues: null,
        away: null,
      };
    if (command === "design_send") {
      const error = { code: "failed", message: refusal };
      throw error;
    }
    return null;
  });
  const sent = (command: string) =>
    calls.filter(([name]) => name === command).map(([, args]) => args);
  return { sent };
}

const marks: PlaceMarks = {
  pins: [],
  open: vi.fn<PlaceMarks["open"]>(),
  pick: vi.fn<PlaceMarks["pick"]>(),
  relocating: false,
  cancel: vi.fn<PlaceMarks["cancel"]>(),
};

/** The Design at its one screen, with its page live. */
async function atScreen(signal = fakeChangeSignal()) {
  render(
    <TestReads signal={signal}>
      <PreviewDiscussionContext.Provider value={{ onFacts: vi.fn(), marks }}>
        <DesignViewer
          artifactId="a"
          versionId="v"
          member="index.html"
          screen="payment"
        />
      </PreviewDiscussionContext.Provider>
    </TestReads>,
  );
  const frame = await waitFor(() => {
    const found = document.querySelector("iframe");
    expect(found).not.toBeNull();
    return found!;
  });
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  /** The last message of a type the page got. */
  const got = (type: string) =>
    waitFor(() => {
      const message = post.mock.calls
        .map(([data]) => data as { type: string; requestId?: number })
        .reverse()
        .find((data) => data.type === type);
      expect(message).toBeDefined();
      return message!;
    });
  const says = (data: object) =>
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", {
          source: frame.contentWindow,
          origin,
          data: { nonce: secret, ...data },
        }),
      );
    });
  const page = frame.parentElement!;
  return { frame, page, got, says };
}

/** A double-click at the open screen, answered with the text there. */
async function doubleClick(
  shown: Awaited<ReturnType<typeof atScreen>>,
  words: string,
  /** What the clicks before it do, after their press. */
  clicked?: () => void,
) {
  await waitFor(() => expect(shown.page.dataset.words).toBeDefined());
  fireEvent.pointerDown(shown.page);
  clicked?.();
  fireEvent.doubleClick(shown.page, { clientX: 10, clientY: 10 });
  const at = await shown.got("words-at");
  shown.says({
    type: "words-found",
    requestId: at.requestId,
    selector: BUTTON,
    words,
  });
}

describe("fixing a word by hand", () => {
  it("leaves the page you write in when an Agent hands it over", async () => {
    const handed = { jobs: [] as DesignWorkJob[] };
    const desk = backend({ handed });
    const signal = fakeChangeSignal();
    const shown = await atScreen(signal);
    await doubleClick(shown, "Pay now");
    const edit = await shown.got("words-edit");

    handed.jobs = [
      {
        chat_id: "c",
        request_id: "r",
        message_id: "m",
        agent_id: null,
        state: "working",
        turn_id: "turn",
        turn_state: "active",
        since: "2027-01-01T10:00:00.000Z",
        comments: [],
        words: [],
        screens: ["payment"],
        handed: ["payment"],
        again: false,
        attempt_id: "attempt",
        kept: false,
        unchanged: false,
        answer: null,
      },
    ];
    act(() => signal.change());
    await waitFor(() =>
      expect(desk.sent("open_artifact_attempt_preview")).toHaveLength(1),
    );
    await act(async () => {});
    expect(document.querySelector("iframe.design-page")).toBe(shown.frame);

    shown.says({
      type: "words-done",
      requestId: edit.requestId,
      words: "Place order",
    });
    await waitFor(() =>
      expect(desk.sent("design_hand_keep").at(-1)).toMatchObject({
        edits: [{ kind: "text", to: "Place order" }],
      }),
    );
    // Written, so the Agent's page takes its place.
    await waitFor(() =>
      expect(document.querySelector("iframe.design-page")).not.toBe(
        shown.frame,
      ),
    );
  });

  it("keeps what you write while the Workspace changes under you", async () => {
    // A draft with a move: every read of it makes the list of screens anew.
    const desk = backend({
      steps: [
        [
          {
            kind: "move",
            thing: "screen",
            id: "payment",
            from: null,
            to: { x: 40, y: 0 },
          },
        ],
      ],
    });
    const signal = fakeChangeSignal();
    const shown = await atScreen(signal);
    await doubleClick(shown, "Pay now");
    const edit = await shown.got("words-edit");

    const reads = desk.sent("design_hand").length;
    act(() => signal.change());
    await waitFor(() =>
      expect(desk.sent("design_hand").length).toBeGreaterThan(reads),
    );
    await act(async () => {});
    shown.says({
      type: "words-done",
      requestId: edit.requestId,
      words: "Place order",
    });

    await waitFor(() =>
      expect(desk.sent("design_hand_keep").at(-1)).toMatchObject({
        edits: [{ kind: "text", screen: "payment", to: "Place order" }],
      }),
    );
  });

  it("writes in the page once core says it can, and keeps it in the draft", async () => {
    const desk = backend();
    const shown = await atScreen();
    await doubleClick(shown, "Pay now");

    const edit = await shown.got("words-edit");
    expect(desk.sent("design_words")).toEqual([
      {
        artifactId: "a",
        versionId: "v",
        screen: "payment",
        words: "Pay now",
        address: BUTTON,
      },
    ]);
    expect(shown.frame.hasAttribute("inert")).toBe(false);
    shown.says({
      type: "words-done",
      requestId: edit.requestId,
      words: "Place order",
    });

    await screen.findByText("Changed a text on Payment");
    const written = {
      kind: "text",
      screen: "payment",
      file: "index.html",
      from: "Pay now",
      to: "Place order",
      address: BUTTON,
      digest: "d",
    };
    expect(desk.sent("design_hand_keep").at(-1)).toMatchObject({
      edits: [written],
    });
    await waitFor(async () =>
      expect(await shown.got("words-apply")).toMatchObject({
        edits: [{ selector: BUTTON, from: "Pay now", to: "Place order" }],
      }),
    );
    expect(shown.frame.hasAttribute("inert")).toBe(true);
  });

  it("offers a comment with the words quoted, and says why", async () => {
    const desk = backend({ words: { status: "refused", why: "repeated" } });
    const shown = await atScreen();
    // The first click of the two opened the box.
    fireEvent.keyDown(
      await screen.findByRole("button", { name: "More for Payment" }),
      { key: "Enter" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "Comment" }));
    const surface = await screen.findByRole("application", {
      name: /^Comment on Payment/,
    });
    fireEvent.keyDown(surface, { key: "Enter" });
    await screen.findByRole("dialog");
    // The press closes the box, and the click that follows opens it again.
    await doubleClick(shown, "Pay", () =>
      fireEvent.keyDown(surface, { key: "Enter" }),
    );

    await screen.findByText(/stand more than once in the page/);
    expect(
      screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Comment" })
        .value,
    ).toBe("Change “Pay” to ");
    expect(desk.sent("design_hand_keep")).toEqual([]);
    // What was only offered does not wait when the box closes.
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Comment" }), {
      key: "Escape",
    });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(desk.sent("design_waiting_keep")).toEqual([]);
  });

  it("asks about a change a newer version made too", async () => {
    const desk = backend({
      choices: [
        {
          id: "c",
          screens: ["payment"],
          title: "Payment",
          subject: "text",
          yours: "Place order",
          theirs: "Pay $76",
          can_yours: true,
          can_theirs: true,
          chosen: null,
        },
      ],
    });
    await atScreen();

    await screen.findByText("One edit needs review");
    screen.getByText("Codex replaced “Pay” in v4. Your other edits still fit.");
    screen.getByText("Current button");
    screen.getByText("Place order");
    screen.getByText("Pay $76");
    screen.getByText("1 edit needs review");
    fireEvent.click(screen.getByRole("button", { name: "Use my text" }));

    await waitFor(() =>
      expect(screen.queryByText("One edit needs review")).toBeNull(),
    );
    expect(desk.sent("design_hand_decide")).toEqual([
      { artifactId: "a", choice: "c", side: "yours" },
    ]);
  });

  it("says Send saves edits first, and why nothing left", async () => {
    backend({
      steps: [
        [
          {
            kind: "text",
            screen: "payment",
            file: "index.html",
            from: "Pay now",
            to: "Place order",
            address: BUTTON,
            digest: "d",
          },
        ],
      ],
      refusal: "decide the edit that needs review before you send",
    });
    await atScreen();
    const field = await screen.findByRole<HTMLTextAreaElement>("textbox", {
      name: "Ask",
    });
    fireEvent.change(field, { target: { value: "Make it green" } });
    const send = screen.getByRole("button", { name: "Send" });
    await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
    expect(send.title).toBe("Saves your change first");
    fireEvent.click(send);

    // The words are React's two, in one paragraph.
    await waitFor(() =>
      expect(document.querySelector(".design-line p")?.textContent).toBe(
        "Not sent. Decide the edit that needs review before you send.",
      ),
    );
    expect(field.value).toBe("Make it green");
  });

  it("opens no box for the second click of a double-click that began outside", async () => {
    backend();
    await atScreen();
    fireEvent.keyDown(
      await screen.findByRole("button", { name: "More for Payment" }),
      { key: "Enter" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "Comment" }));
    const surface = await screen.findByRole("application", {
      name: /^Comment on Payment/,
    });

    fireEvent.pointerDown(surface, { button: 0 });
    fireEvent.mouseDown(surface, { button: 0, detail: 2 });
    fireEvent.pointerUp(surface, { button: 0 });

    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
