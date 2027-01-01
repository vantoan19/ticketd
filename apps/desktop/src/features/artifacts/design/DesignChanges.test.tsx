// @vitest-environment jsdom
import { agentsClient } from "@/features/agents/client";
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
import { TestReads } from "@/lib/workspace-reads/testing";
import type { ChangeSignal } from "@/lib/workspace-reads/change-signal";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { ChatClientContext } from "@/features/chats/client";
import { createHostChatClient } from "@/features/chats/host-client";
import { discussions } from "@/lib/api/discussions";
import type { DesignRequest } from "@/lib/api/design-requests";
import { NO_ATTACHMENTS } from "@/features/chats/composer-attachments";
import { ComposerDraft } from "@/features/chats/drafts";
import { DesignViewer } from "./DesignViewer";
import { BesideChatContext } from "./comments/beside";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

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
const listed = (id: string, title: string) => ({
  id,
  title,
  width: 340,
  height: 648,
  destination: { file: "index.html", query: "", hash: id },
});
const design = {
  screens: [listed("bag", "Bag"), listed("payment", "Payment")],
  states: [],
  flows: [],
};
const changes = {
  base_version_id: "v1",
  base_number: 1,
  note: "Put the total above a bigger Pay button",
  by: "codex",
  comparable: true,
  added: [],
  removed: [],
  changed: ["payment"],
  resized: [],
  maybe: [] as string[],
};

/** A pretend backend where `v2` follows `v1` as `found` says. */
function backend(
  found: Partial<typeof changes> = {},
  picture: (args: { versionId: string; screen: string }) => unknown = () => ({
    status: "ready",
    url: "data:image/png;base64,AAAA",
  }),
  requests: unknown[] = [],
) {
  const asked = vi.fn();
  mockIPC((command, payload) => {
    if (command === "artifact_design") return { status: "ready", design };
    if (command === "open_artifact_preview") return session;
    if (command === "design_changes") return { ...changes, ...found };
    if (command === "design_picture")
      return picture(payload as { versionId: string; screen: string });
    if (command === "design_waiting") return [];
    if (command === "design_requests") {
      asked();
      return { at_work: false, requests, maker: null, held: [] };
    }
    if (command === "agent_list") return [];
    return null;
  });
  return { asked };
}

const marks = (older: PlaceMarks["older"] = []): PlaceMarks => ({
  pins: [],
  older,
  open: vi.fn<PlaceMarks["open"]>(),
  pick: vi.fn<PlaceMarks["pick"]>(),
  relocating: false,
  cancel: vi.fn<PlaceMarks["cancel"]>(),
});

/** A Chat client that knows one harness by name, as the desktop's does. */
const harnesses = {
  ...createHostChatClient(),
  harnessCatalog: () =>
    Promise.resolve([{ id: "codex", name: "Codex", mark_id: "openai" }]),
} as never;

function open(
  given = marks(),
  at?: string,
  showOriginal = vi.fn<(id: string) => void>(),
  fieldPlace: HTMLElement | null = null,
  signal?: ChangeSignal,
  chat: { chatId: string; box: ComposerDraft } | null = null,
) {
  render(
    <ChatClientContext value={harnesses}>
      <TestReads {...(signal && { signal })}>
        <BesideChatContext value={chat}>
          <PreviewDiscussionContext.Provider
            value={{ onFacts: vi.fn(), marks: given, showOriginal, fieldPlace }}
          >
            <DesignViewer
              artifactId="a"
              versionId="v2"
              member="index.html"
              screen={at}
            />
          </PreviewDiscussionContext.Provider>
        </BesideChatContext>
      </TestReads>
    </ChatClientContext>,
  );
}

const line = async (words: string | RegExp) => {
  await screen.findByText(words);
  return screen.getByText(words).closest("[role=status]")!;
};

/** Stands for a page's bridge: loads the page and answers what it is asked for. */
async function answer(
  frame: () => HTMLIFrameElement | null,
  request: "parts" | "elements",
  items: unknown[],
) {
  const page = await waitFor(() => {
    const found = frame();
    expect(found).not.toBeNull();
    return found!;
  });
  const post = vi.spyOn(page.contentWindow!, "postMessage");
  fireEvent.load(page);
  const sent = await waitFor(() => {
    const call = [...post.mock.calls]
      .reverse()
      .find(
        ([message]) =>
          (message as { type: string }).type === `${request}-request`,
      );
    expect(call).toBeDefined();
    return call![0] as { requestId: number };
  });
  act(() => {
    window.dispatchEvent(
      new MessageEvent("message", {
        source: page.contentWindow,
        origin,
        data: {
          type: request,
          nonce: secret,
          requestId: sent.requestId,
          items,
        },
      }),
    );
  });
}

const part = (words: string, y: number) => ({
  tag: "p",
  words,
  look: "",
  x: 20,
  y,
  width: 300,
  height: 40,
  parent: -1,
});

describe("what a new version changed", () => {
  it("draws the mark of the harness that saved it, known by its name", async () => {
    backend({ by: "Codex" });
    open();
    const said = await line(changes.note);
    const mark = await within(said as HTMLElement).findByRole("img", {
      name: "Codex",
    });
    await waitFor(() => expect(mark.querySelector("path")).not.toBeNull());
  });

  it("draws a Personal Agent's own face where she saved it", async () => {
    vi.spyOn(agentsClient, "list").mockResolvedValue([
      { id: "m", name: "Mira", handle: "mira", avatar: "🦊" },
    ] as never);
    backend({ by: "Mira" });
    open();
    const said = (await line(changes.note)) as HTMLElement;

    await waitFor(() =>
      expect(said.querySelector(".agent-face")).not.toBeNull(),
    );
  });

  it("says the note, leads to the screen and shows how it was before", async () => {
    backend();
    open();
    await line(changes.note);
    fireEvent.click(
      await screen.findByRole("button", { name: "Show Payment" }),
    );
    // Both pages of the open screen stay loaded, one over the other.
    const before = await screen.findByLabelText("Payment, before");
    expect(before.hasAttribute("data-shown")).toBe(false);
    fireEvent.click(screen.getByRole("radio", { name: "Before" }));
    expect(before.hasAttribute("data-shown")).toBe(true);
    // The version shown stands beside the screen's name.
    const name = document.querySelector<HTMLElement>(
      '[data-screen="payment"] .design-screen-name',
    )!;
    within(name).getByText(`v${changes.base_number}`);
    fireEvent.click(screen.getByRole("radio", { name: "Now" }));
    expect(within(name).queryByText(`v${changes.base_number}`)).toBeNull();
    expect(screen.getByLabelText("Payment, before")).toBe(before);
    expect(before.hasAttribute("data-shown")).toBe(false);
  });

  it("offers no Resolve beside a Chat, where the line is short", async () => {
    backend();
    // The changed screen is open, so the line compares it and needs no link.
    open(marks(), "payment", undefined, null, undefined, {
      chatId: "chat",
      box: new ComposerDraft(NO_ATTACHMENTS),
    });
    const said = await line(changes.note);
    await waitFor(() =>
      expect(screen.getByRole("radio", { name: "Before" })).not.toBeNull(),
    );
    expect(said.hasAttribute("data-short")).toBe(true);
    expect(screen.queryByRole("button", { name: /^Resolve/ })).toBeNull();
    expect(
      screen.queryByRole("button", { name: /^Show |^\d+ screens$/ }),
    ).toBeNull();
  });

  it("keeps only Before and Now on the canvas while the Discussion is open", async () => {
    backend();
    open(marks(), "payment", undefined, document.createElement("div"));

    const before = await screen.findByRole("radio", { name: "Before" });
    const line = before.closest("[role=status]") as HTMLElement;
    // The words stand in the conversation.
    expect(line.textContent).not.toContain(changes.note);
    within(line).getByRole("button", { name: "Hide" });
  });

  it("outlines the new parts of the open screen until something is done", async () => {
    backend();
    open(marks(), "payment");
    await line(changes.note);
    await answer(
      () => document.querySelector('[aria-label="Payment, before"]'),
      "parts",
      [part("Pay", 500)],
    );
    await answer(() => document.querySelector("iframe.design-page"), "parts", [
      part("Total $76", 400),
      part("Pay", 500),
    ]);
    const outlines = () => document.querySelectorAll(".design-change-new");
    await waitFor(() => expect(outlines()).toHaveLength(1));
    fireEvent.keyDown(document.body, { key: "a" });
    expect(outlines()).toHaveLength(0);
  });

  it("claims nothing is different only after comparing the pictures", async () => {
    let drawn = false;
    backend({ note: null, changed: [], maybe: ["payment"] } as never, () =>
      drawn
        ? { status: "ready", url: "data:image/png;base64,AAAA" }
        : { status: "later" },
    );
    open();
    await line("Comparing…");
    drawn = true;
    await screen.findByText(
      "Nothing looks different from v1",
      {},
      { timeout: 5000 },
    );
    expect(screen.queryByRole("radio", { name: "Before" })).toBeNull();
  });

  it("names the screens whose pictures differ where there is no note", async () => {
    backend(
      { note: null, changed: [], maybe: ["bag", "payment"] } as never,
      ({ versionId, screen: id }) => ({
        status: "ready",
        url: id === "payment" && versionId === "v2" ? "new" : "old",
      }),
    );
    open();
    await line("Changed Payment");
  });

  it("gives no count and no list until every screen is compared", async () => {
    let drawn = false;
    backend({ maybe: ["bag"] } as never, ({ screen: id, versionId }) =>
      id === "bag" && !drawn
        ? { status: "later" }
        : { status: "ready", url: versionId },
    );
    open();
    const said = await line(changes.note);
    within(said as HTMLElement).getByText("Comparing…");
    expect(
      screen.queryByRole("button", { name: /^\d+ screens|^Show/ }),
    ).toBeNull();
    drawn = true;
    await screen.findByRole("button", { name: "2 screens" }, { timeout: 5000 });
    expect(screen.queryByText("Comparing…")).toBeNull();
  });

  it("compares first the screens whose comments were sent", async () => {
    const asked: string[] = [];
    mockIPC((command, payload) => {
      if (command === "artifact_design") return { status: "ready", design };
      if (command === "open_artifact_preview") return session;
      if (command === "design_changes")
        return { ...changes, changed: [], maybe: ["bag", "payment"] };
      if (command === "design_picture") {
        const { versionId, screen: id } = payload as {
          versionId: string;
          screen: string;
        };
        // Only the comparison asks for pictures of the version before.
        if (versionId === "v1") asked.push(id);
        return { status: "ready", url: "data:image/png;base64,AAAA" };
      }
      if (command === "design_requests")
        return {
          requests: [
            {
              request_id: "r1",
              chat_id: "chat",
              message_id: "m1",
              version_id: "v1",
              state: "answered",
              paused: false,
              result: { version_id: "v2", number: 2 },
              waiting_version: null,
              comments: [
                {
                  discussion_id: "one",
                  reply_entry_id: null,
                  general: false,
                },
              ],
              ask: false,
              again: true,
              answered_by: "codex",
              harness: "codex",
              agent_id: null,
              answer: null,
            } satisfies DesignRequest,
          ],
          maker: null,
          at_work: false,
          held: [],
        };
      if (command === "design_waiting") return [];
      if (command === "agent_list") return [];
      return null;
    });
    open({
      ...marks(),
      pins: [
        {
          id: "one",
          number: 1,
          count: 1,
          current: false,
          items: [{ id: "one", words: "Wider" }],
          locator: {
            kind: "design",
            screen: "payment",
            state: null,
            flow: null,
            step: null,
            title: "Payment",
            selector: null,
            words: "Whole screen",
            control: false,
            x: 0,
            y: 0,
            width: 10,
            height: 10,
          },
        },
      ],
    });
    await waitFor(() => expect(asked.length).toBeGreaterThan(0));
    expect(asked[0]).toBe("payment");
  });

  it("resolves the comments this version answered with one click", async () => {
    const resolve = vi
      .spyOn(discussions, "setResolved")
      .mockRejectedValueOnce(new Error("busy"))
      .mockResolvedValue({} as never);
    mockIPC((command) => {
      if (command === "artifact_design") return { status: "ready", design };
      if (command === "open_artifact_preview") return session;
      if (command === "design_changes") return changes;
      if (command === "design_picture")
        return { status: "ready", url: "data:image/png;base64,AAAA" };
      if (command === "design_requests")
        return {
          requests: [
            {
              request_id: "r1",
              chat_id: "chat",
              message_id: "m1",
              version_id: "v1",
              state: "answered",
              paused: false,
              result: { version_id: "v2", number: 2 },
              waiting_version: null,
              comments: ["one", "two", "gone"].map((id) => ({
                discussion_id: id,
                reply_entry_id: `reply-${id}`,
                general: false,
              })),
              ask: false,
              again: true,
              answered_by: "codex",
              harness: "codex",
              agent_id: null,
              answer: null,
            } satisfies DesignRequest,
          ],
          maker: null,
          at_work: false,
          held: [],
        };
      if (command === "design_waiting") return [];
      if (command === "agent_list") return [];
      return null;
    });
    // "gone" was resolved already, so nothing shows it.
    open(
      marks([
        {
          id: "one",
          number: 1,
          count: 2,
          current: false,
          versionId: "v1",
          versionNumber: 1,
          ids: ["one", "two"],
          items: [
            { id: "one", words: "Bigger" },
            { id: "two", words: "Green" },
          ],
          locator: {
            kind: "design",
            screen: "payment",
            state: null,
            flow: null,
            step: null,
            title: "Payment",
            selector: null,
            words: "Whole screen",
            control: false,
            x: 0,
            y: 0,
            width: 10,
            height: 10,
          },
        },
      ]),
    );
    const button = await screen.findByRole("button", {
      name: "Resolve 2 comments",
    });
    expect(button.textContent).toBe("Resolve 2");
    expect(button.dataset.size).toBe("compact");
    fireEvent.click(button);
    await screen.findByText("Not resolved. Try again.");
    fireEvent.click(screen.getByRole("button", { name: /^Resolve/ }));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: /^Resolve/ })).toBeNull(),
    );
    expect(screen.queryByText(changes.note)).toBeNull();
    const done = resolve.mock.calls.map(([id, to]) => `${id} ${to}`);
    expect(new Set(done)).toEqual(new Set(["one true", "two true"]));
    resolve.mockRestore();
  });

  it("says when the version before can no longer be compared", async () => {
    backend({ comparable: false, changed: [] } as never);
    open();
    await line(`${changes.note} · v1 can no longer be compared`);
    expect(screen.queryByRole("radio", { name: "Before" })).toBeNull();
  });

  it("is past once a later request has ended without a version", async () => {
    const request = (
      id: string,
      state: DesignRequest["state"],
      number: number | null,
    ): DesignRequest => ({
      request_id: id,
      chat_id: "c",
      message_id: id,
      version_id: "v1",
      state,
      paused: false,
      result: number == null ? null : { version_id: "v2", number },
      waiting_version: null,
      comments: [],
      ask: false,
      again: true,
      answered_by: "Codex",
      harness: "codex",
      agent_id: null,
      answer: null,
    });
    const { asked } = backend({}, undefined, [
      request("r1", "answered", 2),
      request("r2", "unanswered", null),
    ]);
    open();

    await waitFor(() => expect(asked).toHaveBeenCalled());
    // Long enough for the line to have been drawn if it were going to be.
    await new Promise((done) => setTimeout(done, 100));
    expect(screen.queryByRole("radio", { name: "Before" })).toBeNull();
  });

  it("leaves Before when its line goes while you look", async () => {
    const requests: unknown[] = [];
    backend({}, undefined, requests);
    const signal = fakeChangeSignal();
    open(marks(), "payment", undefined, null, signal);
    await line(changes.note);
    const before = await screen.findByLabelText("Payment, before");
    fireEvent.click(screen.getByRole("radio", { name: "Before" }));
    expect(before.hasAttribute("data-shown")).toBe(true);

    requests.push({
      request_id: "r",
      chat_id: "c",
      message_id: "r",
      version_id: "v2",
      state: "unanswered",
      paused: false,
      result: null,
      waiting_version: null,
      comments: [],
      ask: false,
      again: true,
      answered_by: "Codex",
      harness: "codex",
      agent_id: null,
      answer: null,
    } satisfies DesignRequest);
    act(() => signal.change());

    await waitFor(() =>
      expect(screen.queryByRole("radio", { name: "Before" })).toBeNull(),
    );
    expect(
      screen.queryByLabelText("Payment, before")?.hasAttribute("data-shown") ??
        false,
    ).toBe(false);
  });

  it("stays away once it is hidden", async () => {
    backend();
    open();
    await line(changes.note);
    fireEvent.click(screen.getByRole("button", { name: "Hide" }));
    expect(screen.queryByText(changes.note)).toBeNull();
    cleanup();
    open();
    await screen.findByRole("button", { name: "Bag" });
    expect(screen.queryByText(changes.note)).toBeNull();
  });

  it("moves a pin to the new version when exactly one part fits", async () => {
    backend({}, undefined, [
      {
        request_id: "send",
        chat_id: "maker",
        message_id: "m",
        version_id: "v1",
        state: "answered",
        paused: false,
        result: { version_id: "v2", number: 2 },
        waiting_version: null,
        comments: [
          { discussion_id: "moved", reply_entry_id: "e", general: true },
        ],
        ask: false,
        again: true,
        answered_by: "Codex",
        harness: "codex",
        agent_id: null,
        answer: null,
      } satisfies DesignRequest,
    ]);
    const pinned = (id: string, number: number, words: string) => ({
      id,
      number,
      count: 1,
      current: false,
      versionId: "v1",
      versionNumber: 1,
      ids: [id],
      items: [{ id, words }],
      locator: {
        kind: "design" as const,
        screen: "payment",
        state: null,
        flow: null,
        step: null,
        title: "Payment",
        selector: "#app > button",
        words,
        control: true,
        x: 0,
        y: 0,
        width: 10,
        height: 10,
      },
    });
    open(marks([pinned("moved", 1, "Pay button"), pinned("lost", 2, "Gone")]));
    await answer(
      () => document.querySelector("iframe.design-probe"),
      "elements",
      [
        {
          selector: "#app > button",
          words: "Pay",
          name: "Pay button",
          control: true,
          x: 20,
          y: 560,
          width: 300,
          height: 48,
        },
      ],
    );
    const moved = await screen.findByRole("button", {
      name: "Comment 1 on Pay button",
    });
    expect(screen.queryByRole("button", { name: /^Comment 2 on/ })).toBeNull();
    // Its general answer came with this version and is not read yet.
    await waitFor(() => expect(moved.hasAttribute("data-fresh")).toBe(true));
  });

  it("says once that a comment whose part is gone stayed behind", async () => {
    backend();
    const showOriginal = vi.fn<(id: string) => void>();
    const gone = {
      id: "stayed",
      number: 1,
      count: 1,
      current: false,
      versionId: "v1",
      versionNumber: 1,
      ids: ["stayed"],
      items: [{ id: "stayed", words: "What about four digits?" }],
      locator: {
        kind: "design" as const,
        screen: "payment",
        state: null,
        flow: null,
        step: null,
        title: "Payment",
        selector: "#app > p",
        words: "“Use the three digits”",
        control: false,
        x: 0,
        y: 0,
        width: 10,
        height: 10,
      },
    };
    open(marks([gone]), undefined, showOriginal);
    await answer(
      () => document.querySelector("iframe.design-probe"),
      "elements",
      [],
    );
    await screen.findByText("One comment stayed behind");
    screen.getByText(
      "“Use the three digits” was removed. Its comment stays on v1.",
    );

    fireEvent.click(screen.getByRole("button", { name: "View on v1" }));

    expect(showOriginal).toHaveBeenCalledWith("stayed");
    await waitFor(() =>
      expect(screen.queryByText("One comment stayed behind")).toBeNull(),
    );
    cleanup();
    open(marks([gone]));
    await screen.findByRole("button", { name: "More for Payment" });
    expect(screen.queryByText("One comment stayed behind")).toBeNull();
  });
});
