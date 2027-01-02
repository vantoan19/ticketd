// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { invoke } from "@tauri-apps/api/core";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { clearQuoteDrafts, quoteDraft } from "@/features/chats/quotes";
import { setTranscriptDetail } from "@/features/chats/transcript-detail";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const at = "2026-11-10T10:00:00Z";
const you: TranscriptItem = {
  id: "u1",
  at,
  kind: "user",
  text: "Add a limiter",
  delivery: "delivered",
};
const reply: TranscriptItem = {
  id: "r1",
  at,
  kind: "response",
  text: "Added the limiter.",
  state: "complete",
};
const steps = [
  { text: "Read the handler", status: "completed" as const },
  {
    text: "Add the limiter",
    status: "in_progress" as const,
    active_label: "Adding the limiter",
  },
];
const plan = (state: "running" | "ended"): TranscriptItem => ({
  id: "plan-1",
  at,
  kind: "plan",
  turn_id: "turn-1",
  state,
  steps,
});

async function open(
  chat: MockChat,
  client = createMockChatClient({ chats: [chat] }),
) {
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });
  return client;
}

test("a finished Turn groups only its generated images and opens each original", async () => {
  const generated = [
    "00000000-0000-4000-8000-000000000001",
    "00000000-0000-4000-8000-000000000002",
  ].map((id) => ({
    id,
    kind: "generated_image" as const,
    width: 180,
    height: 255,
  }));
  await open({
    chat: chatState({ id: "covers", title: "Draw four covers" }),
    items: [
      you,
      {
        id: "read-reference",
        kind: "steps",
        at,
        steps: [
          {
            kind: "read",
            target: "old-cover.png",
            state: "done",
            pictures: [
              {
                id: "00000000-0000-4000-8000-000000000003",
                kind: "opened_image",
                width: 180,
                height: 255,
              },
            ],
          },
        ],
      },
      {
        id: "draw-covers",
        kind: "steps",
        at,
        steps: [
          {
            kind: "other",
            target: "Drew two covers",
            state: "done",
            pictures: generated,
          },
          {
            kind: "other",
            target: "Reported the covers",
            state: "done",
            pictures: generated,
          },
        ],
      },
      reply,
    ],
  });

  const result = within(
    screen.getByRole("region", { name: "Generated images" }),
  );
  expect(
    result.getAllByRole("button", { name: /^Open generated image/ }),
  ).toHaveLength(2);
  expect(result.queryByRole("button", { name: /opened image/ })).toBeNull();
  fireEvent.click(
    result.getByRole("button", { name: "Open generated image 2" }),
  );
  const viewer = within(await screen.findByRole("dialog"));
  expect(
    viewer.getByRole("heading", { name: "Generated image 2 of 2" }),
  ).toBeTruthy();
  fireEvent.click(viewer.getByRole("button", { name: "Previous picture" }));
  expect(
    viewer.getByRole("heading", { name: "Generated image 1 of 2" }),
  ).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  fireEvent.click(result.getByRole("button", { name: "2 images" }));
  expect(
    await screen.findByRole("heading", { name: "Generated image 1 of 2" }),
  ).toBeTruthy();
});

test("a finished Turn groups screenshots with its checks", async () => {
  const pictures = [1, 2].map((id) => ({
    id: `00000000-0000-4000-8000-00000000000${id}`,
    kind: "screenshot" as const,
    width: 640,
    height: 360,
  }));
  const chat: MockChat = {
    chat: chatState({ id: "compare", title: "Compare the print panel" }),
    items: [
      you,
      {
        id: "check",
        at,
        kind: "steps",
        steps: [
          { kind: "other", target: "Print panel", state: "done", pictures },
          {
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "done",
          },
        ],
      },
      reply,
    ],
  };
  const client = createMockChatClient({ chats: [chat] });
  client.turnScreenshots = async () => ({
    pictures,
    before: pictures[0]!,
    after: pictures[1]!,
    changed_since: 0,
  });
  client.compareStepPictures = async () => ({ same: false, region: null });
  client.readStepPicture = async () => Uint8Array.of(137, 80, 78, 71);
  await open(chat, client);
  const results = within(screen.getByRole("group", { name: "Turn results" }));
  expect(
    await results.findByRole("button", { name: "Open after" }),
  ).toBeTruthy();
  expect(results.getByText("Print panel")).toBeTruthy();
  expect(results.getByText("Check passed")).toBeTruthy();
});

test("Turn results keep the latest outcome of each check and open its output", async () => {
  await open({
    chat: chatState({ id: "latest-checks", title: "Check the dates" }),
    items: [
      you,
      {
        id: "first-test",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "done",
          },
        ],
      },
      {
        id: "last-test",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "failed",
            output: "The dates test still fails.",
          },
        ],
      },
      {
        id: "types",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: "npm run typecheck",
            command: "npm run typecheck",
            state: "done",
          },
        ],
      },
      reply,
    ],
  });
  const results = screen.getByRole("group", { name: "Turn results" });
  fireEvent.click(
    within(results).getByRole("button", { name: /1 of 2 checks failed/ }),
  );
  expect(within(results).getByText("The dates test still fails.")).toBeTruthy();
  expect(
    within(results).getByRole("button", { name: /npm run typecheck, Passed/ }),
  ).toBeTruthy();
});

test.each([true, false])(
  "after Stop the Turn results show which changes went unchecked (check ran: %s)",
  async (ranCheck) => {
    await open({
      chat: chatState({
        id: "stop-checks",
        title: "Stop the changes",
        activity: "working",
      }),
      items: [
        { ...you, turn_id: "turn-1" },
        {
          id: "work",
          at,
          kind: "steps",
          turn_id: "turn-1",
          steps: [
            ...(ranCheck
              ? [
                  {
                    kind: "run" as const,
                    target: "npm test",
                    command: "npm test",
                    state: "done" as const,
                  },
                ]
              : []),
            {
              kind: "edit",
              target: "dates.ts",
              targets: [{ text: "dates.ts" }],
              state: "done",
            },
            {
              kind: "edit",
              target: "dates.ts",
              targets: [{ text: "dates.ts" }],
              state: "done",
            },
          ],
        },
      ],
    });
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await screen.findByText(
      "You stopped this turn. Edits already made are kept.",
    );
    const results = within(
      await screen.findByRole("group", { name: "Turn results" }),
    );
    if (ranCheck) {
      expect(
        await results.findByRole("button", {
          name: /Check passed.*1 file changed since/,
        }),
      ).toBeTruthy();
    } else {
      expect(await results.findByText("No checks ran")).toBeTruthy();
    }
  },
);

test("an unclassified command leaves the checks outcome uncertain", async () => {
  await open({
    chat: chatState({ id: "unclassified-check", title: "Check the output" }),
    items: [
      you,
      {
        id: "unclassified-work",
        at,
        kind: "steps",
        steps: [
          { kind: "edit", target: "dates.ts", targets: [{ text: "dates.ts" }] },
          {
            kind: "run",
            target: "./verify.sh",
            command: "./verify.sh",
            state: "failed",
          },
        ],
      },
    ],
  });
  const results = within(screen.getByRole("group", { name: "Turn results" }));
  expect(results.getByText("No check results recorded")).toBeTruthy();
  expect(results.queryByText("No checks ran")).toBeNull();
});

test("reasoning reads how long it took and opens its text; one without text leaves", async () => {
  await open({
    chat: chatState({ id: "reasoning-fold", title: "Limiter" }),
    items: [
      you,
      {
        id: "rs-1",
        at,
        kind: "reasoning",
        turn_id: "turn-1",
        state: "done",
        started_at: 1_000,
        ended_at: 13_000,
        text: "The handler has **no** limit.",
      },
      {
        id: "rs-2",
        at,
        kind: "reasoning",
        turn_id: "turn-1",
        state: "done",
        started_at: 1_000,
        ended_at: 2_000,
      },
      {
        id: "rs-3",
        at,
        kind: "reasoning",
        turn_id: "turn-1",
        state: "not_finished",
        started_at: 1_000,
        ended_at: 9_000,
      },
      reply,
    ],
  });
  // Reasoning folds with the turn's steps at one level.
  fireEvent.click(screen.getByRole("button", { name: "Thought" }));
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  const row = screen.getByRole("button", {
    name: "Show reasoning, thought for 12 seconds",
  });
  expect(row.textContent).toContain("Thought for 12s");
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("no").tagName).toBe("STRONG");
  // Cut off, it says so; finished with nothing shown, it is gone.
  expect(screen.getByText("Not finished")).toBeTruthy();
  expect(screen.getAllByText(/^Thought for/)).toHaveLength(2);
});

test("a running plan lives in the dock; an unfinished one becomes a card that saves as a checklist", async () => {
  const client = await open({
    chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
    items: [you, plan("running")],
  });
  const pill = screen.getByRole("button", { name: /1 of 2 done/ });
  expect(pill.textContent).toContain("Plan 1 of 2 done");
  expect(pill.textContent).toContain("Adding the limiter");
  fireEvent.click(pill);
  expect(
    document
      .querySelector('[data-slot="popover-content"]')
      ?.getAttribute("data-side"),
  ).toBe("top");
  fireEvent.click(pill);
  expect(screen.queryByRole("region", { name: /^Plan/ })).toBeNull();

  client.push("c1", plan("ended"));
  client.push("c1", reply);
  client.patch("c1", { activity: "idle" });
  const card = await screen.findByRole("region", { name: "Plan, 1 of 2 done" });
  expect(
    within(card).getByText("· Not finished", { exact: false }),
  ).toBeTruthy();
  const doneIcon = within(card).getByRole("img", { name: "Done" });
  expect(doneIcon.getAttribute("width")).toBe("14");
  expect(doneIcon.getAttribute("height")).toBe("14");
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /1 of 2 done/ })).toBeNull(),
  );

  const save = vi.spyOn(client, "saveAsDocument");
  const saveButton = within(card).getByRole("button", {
    name: "Save as Document",
  });
  expect(saveButton.getAttribute("data-size")).toBe("compact");
  expect(
    saveButton.closest('[data-slot="card-footer-trailing"]'),
  ).not.toBeNull();
  fireEvent.click(saveButton);
  const dialog = await screen.findByRole("dialog");
  expect(dialog.textContent).toContain("Only completed steps will be checked");
  fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
  await waitFor(() => expect(client.savedDocuments).toHaveLength(1));
  expect(save).toHaveBeenCalledWith(
    "c1",
    "plan-1",
    "Plan: Read the handler",
    expect.objectContaining({ kind: "plan", steps }),
  );
});

test("a finished plan is one row in its turn", async () => {
  await open({
    chat: chatState({ id: "plan-fold", title: "Limiter" }),
    items: [
      you,
      {
        ...plan("ended"),
        steps: steps.map((step) => ({ ...step, status: "completed" })),
      } as TranscriptItem,
      reply,
    ],
  });
  fireEvent.click(screen.getByRole("button", { name: "Planned" }));
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  expect(screen.getByText("Plan · 2 of 2 done")).toBeTruthy();
  expect(screen.queryByRole("region", { name: /^Plan/ })).toBeNull();
});

test("the files changed button opens a single Turn Changes tab", async () => {
  await open({
    chat: chatState({ id: "c1", title: "Limiter" }),
    items: [
      you,
      {
        id: "check",
        at,
        kind: "steps",
        turn_id: "turn-1",
        steps: [
          {
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "done",
          },
        ],
      },
      {
        id: "files-1",
        at,
        kind: "files",
        turn_id: "turn-1",
        state: "ended",
        files: ["src/limiter.ts", "src/handler.ts"].map((path) => ({
          path,
          open_path: `/work/${path}`,
          kind: "modified",
          confirmed: true,
        })),
      },
      reply,
    ],
  });
  const row = screen.getByRole("button", { name: /2 files changed/ });
  expect(within(row).getByText("limiter.ts, handler.ts")).toBeTruthy();
  const check = screen.getByRole("button", { name: /Check passed/ });
  expect(
    row.compareDocumentPosition(check) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  fireEvent.click(row);
  expect(await screen.findByRole("tab", { name: "Turn Changes" })).toBeTruthy();
});

test("changed files below the response open every recorded file in one tab", async () => {
  const files: TranscriptItem = {
    id: "files-1",
    at,
    kind: "files",
    turn_id: "turn-1",
    state: "ended",
    files: [
      {
        path: "src/limiter.ts",
        open_path: "/work/src/limiter.ts",
        kind: "added",
        added_lines: 48,
        removed_lines: 0,
        confirmed: true,
      },
      {
        path: "src/handler.ts",
        open_path: "/work/src/handler.ts",
        kind: "modified",
        added_lines: 5,
        removed_lines: 7,
        confirmed: true,
      },
      {
        path: "README.md",
        open_path: "/work/README.md",
        kind: "modified",
        confirmed: false,
      },
    ],
  };
  const client = await open({
    chat: chatState({
      id: "c1",
      title: "Limiter",
      folder: { path: "/work", name: "work" },
    }),
    // Recorded at the first edit, before the response.
    items: [you, files, reply],
  });
  const readChanges = vi.spyOn(client, "turnChanges").mockResolvedValue({
    files: files.files.map((file) => ({
      path: file.path,
      paths: [file.path, file.open_path],
      from: null,
      diffs: [],
      incomplete: !file.confirmed,
    })),
    commands: ["npm test", "node update.js"],
    incomplete: false,
  });
  const results = within(screen.getByRole("group", { name: "Turn results" }));
  const row = results.getByRole("button", {
    name: "3 files changed · 1 not confirmed +53 −7",
  });
  expect(row.getAttribute("aria-describedby")).toBe(
    within(row).getByText("limiter.ts, handler.ts, README.md").id,
  );
  expect(results.queryByRole("list", { name: "Changed files" })).toBeNull();
  // Below the response.
  const response = within(screen.getByLabelText("Conversation")).getByText(
    "Added the limiter.",
  );
  expect(
    response.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  fireEvent.click(row);
  const panel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    panel.getByRole("tab", { name: "Turn Changes", selected: true }),
  ).toBeTruthy();
  const changes = within(
    await panel.findByRole("region", { name: "Recorded file changes" }),
  );
  expect(
    changes.getAllByRole("heading").map((heading) => heading.textContent),
  ).toEqual(["src/limiter.ts", "src/handler.ts", "README.md"]);
  expect(
    changes.getByText("A command may have changed more files."),
  ).toBeTruthy();
  expect(
    changes.getByText("The edit contents were not recorded."),
  ).toBeTruthy();
  expect(readChanges).toHaveBeenCalledExactlyOnceWith(
    "c1",
    "files-1",
    undefined,
  );
  expect(client.openedFiles).toEqual([]);
  const clicked = vi.spyOn(client, "previewClickedFile");
  const read = vi
    .spyOn(client, "previewLocalFile")
    .mockResolvedValue({ kind: "text", text: "Latest limiter" });
  fireEvent.click(
    changes.getByRole("button", { name: "Open current file src/limiter.ts" }),
  );
  const preview = await panel.findByRole("document", {
    name: "Text of limiter.ts",
  });
  expect(preview.textContent).toContain("Latest limiter");
  expect(read).toHaveBeenCalledWith("c1", "src/limiter.ts");
  expect(clicked).not.toHaveBeenCalled();
});

test("during a live turn, the changed files row waits until the turn ends", async () => {
  await open({
    chat: chatState({
      id: "c-live-files",
      title: "Live files",
      activity: "working",
      folder: { path: "/work", name: "work" },
    }),
    items: [
      { ...you, turn_id: "t1" },
      {
        id: "turn:t1",
        at,
        kind: "turn",
        turn_id: "t1",
        started_at: at,
        outcome: "active",
      },
      {
        id: "files-live",
        at,
        kind: "files",
        turn_id: "t1",
        state: "ended",
        files: [
          {
            path: "src/limiter.ts",
            open_path: "/work/src/limiter.ts",
            kind: "modified",
            added_lines: 4,
            removed_lines: 1,
            confirmed: true,
          },
        ],
      },
    ],
  });
  expect(screen.queryByRole("button", { name: /1 file changed/ })).toBeNull();
});

test("context stays visible in Details and gains a composer ring at 80%", async () => {
  const context = (used: number) => ({
    used,
    window: 200_000,
    categories: [{ name: "Messages", tokens: 100_000 }],
    compacts_at: 167_000,
    at: Date.now(),
  });
  const client = await open({
    chat: chatState({
      id: "c1",
      title: "Limiter",
      activity: "working",
      context: context(158_000),
    }),
    items: [you],
  });
  // Below 80%, hidden in the composer.
  expect(screen.queryByRole("button", { name: /^Context window:/ })).toBeNull();
  // Details still shows it below 80%.
  const detailsToggle = screen.queryAllByRole("button", {
    name: /^Details/,
  })[0];
  if (detailsToggle?.getAttribute("aria-pressed") === "false") {
    fireEvent.click(detailsToggle);
  }
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(within(rail).getByText("158k / 200k")).toBeTruthy();

  // The ring first appears at 80%, before Stop.
  act(() => client.patch("c1", { context: context(160_000) }));
  const atEighty = await screen.findByRole("button", {
    name: "Context window: 80% used, 160k of 200k tokens",
  });
  expect(atEighty.textContent).toBe("");
  const stop = screen.getByRole("button", { name: "Stop" });
  expect(
    atEighty.compareDocumentPosition(stop) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  // Opens the Chat's one context popover, at its Context group, and Esc returns focus.
  act(() => client.patch("c1", { context: context(164_000) }));
  const count = await screen.findByRole("button", {
    name: "Context window: 82% used, 164k of 200k tokens",
  });
  fireEvent.click(count);
  const popover = await screen.findByRole("dialog", { name: "Chat context" });
  const group = within(popover).getByRole("group", { name: "Context" });
  expect(group.textContent).toContain("164k / 200k");
  expect(group.textContent).toContain("82% used · Compacts near 167k");
  fireEvent.keyDown(popover, { key: "Escape" });
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Chat context" })).toBeNull(),
  );
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: /Codex$/ }),
  );
});

test("while reasoning runs it is the turn's one spinner: no working line under it", async () => {
  await open({
    chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
    items: [
      { ...you, turn_id: "turn-1" },
      {
        id: "turn:turn-1",
        at,
        kind: "turn",
        turn_id: "turn-1",
        started_at: at,
        outcome: "active",
      },
      {
        id: "rs-1",
        at,
        kind: "reasoning",
        turn_id: "turn-1",
        state: "running",
        started_at: Date.now(),
      },
    ],
  });
  expect(screen.getByText(/^Thinking/)).toBeTruthy();
  expect(document.querySelector(".chat-working")).toBeNull();
});

test("saving a merged final response sends all source IDs and joined text", async () => {
  const first: TranscriptItem = {
    id: "r1",
    at,
    kind: "response",
    turn_id: "turn-1",
    text: "First paragraph.",
    state: "complete",
  };
  const second: TranscriptItem = {
    id: "r2",
    at,
    kind: "response",
    turn_id: "turn-1",
    text: "Second paragraph.",
    state: "complete",
  };
  const client = await open({
    chat: chatState({ id: "c1", title: "Limiter" }),
    items: [{ ...you, turn_id: "turn-1" }, first, second],
  });
  const save = vi.spyOn(client, "saveAsDocument");

  fireEvent.click(screen.getByRole("button", { name: "Save as Document" }));
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
  await waitFor(() => expect(client.savedDocuments).toHaveLength(1));
  expect(save).toHaveBeenCalledWith(
    "c1",
    "r1",
    "First paragraph.",
    expect.objectContaining({
      kind: "response",
      text: "First paragraph.\n\nSecond paragraph.",
      sourceIds: ["r1", "r2"],
    }),
  );
});

test("Find in Chat locates and highlights turn failure StopMarker text (T-UB710)", async () => {
  await open({
    chat: chatState({ id: "spend-cap-chat", title: "Spend Cap Repro" }),
    items: [
      { ...you, turn_id: "turn-1" },
      {
        id: "step-1",
        at,
        kind: "steps",
        turn_id: "turn-1",
        steps: [{ kind: "read", target: "src/app.ts", state: "done" }],
      },
      {
        id: "fail-1",
        at,
        kind: "marker",
        turn_id: "turn-1",
        reason: "failed",
        message: "You hit your spend cap.",
      },
    ],
  });

  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const search = await screen.findByRole("searchbox", { name: "Find in Chat" });
  fireEvent.change(search, { target: { value: "spend cap" } });

  expect(screen.getByText("1 of 1")).toBeTruthy();
  const stopLine = document.querySelector('[data-chat-search="fail-1"]');
  expect(stopLine).not.toBeNull();
  expect(stopLine?.textContent).toContain("You hit your spend cap.");
  expect(stopLine?.hasAttribute("data-chat-active-match")).toBe(true);
});

test("user bubbles render inline code, file:line chips, and external Show more past 8 lines", async () => {
  const watchers = new Map<Element, ResizeObserverCallback>();
  const origObserver = window.ResizeObserver;
  window.ResizeObserver = class {
    #cb: ResizeObserverCallback;
    constructor(cb: ResizeObserverCallback) {
      this.#cb = cb;
    }
    observe(target: Element) {
      watchers.set(target, this.#cb);
    }
    unobserve() {}
    disconnect() {}
  };
  try {
    await open({
      chat: chatState({ id: "bubble-c", title: "User Bubble Check" }),
      items: [
        {
          id: "u-chips",
          at,
          kind: "user",
          text: "Wire `guard_dev_workspace()` into `storage.rs:43` and check src/tokens.ts:12 across lines.",
          delivery: "delivered",
        },
      ],
    });

    const bubble = document.querySelector<HTMLElement>(".chat-you")!;
    expect(bubble.querySelector("code.inline-code")?.textContent).toBe(
      "guard_dev_workspace()",
    );
    expect(
      within(bubble).getByRole("button", { name: "storage.rs:43" }),
    ).toBeTruthy();
    expect(
      within(bubble).getByRole("button", { name: "src/tokens.ts:12" }),
    ).toBeTruthy();

    const clampBox = bubble.firstElementChild as HTMLElement;
    clampBox.style.lineHeight = "24px";
    Object.defineProperty(clampBox, "clientHeight", {
      configurable: true,
      value: 192,
    });
    Object.defineProperty(clampBox, "scrollHeight", {
      configurable: true,
      value: 192,
    });
    act(() => watchers.get(clampBox)?.([], {} as unknown as ResizeObserver));
    expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();

    Object.defineProperty(clampBox, "scrollHeight", {
      configurable: true,
      value: 216,
    });
    act(() => watchers.get(clampBox)?.([], {} as unknown as ResizeObserver));
    const more = screen.getByRole("button", { name: "Show more" });
    expect(bubble.contains(more)).toBe(false);
  } finally {
    window.ResizeObserver = origObserver;
  }
});

test("honors useTranscriptDetail() Summary / Standard / Verbose and excludes context-injection from step counts", async () => {
  setTranscriptDetail("standard");
  try {
    await open({
      chat: chatState({ id: "detail-density", title: "Density" }),
      items: [
        { ...you, turn_id: "turn-1" },
        {
          id: "turn-meta",
          at,
          kind: "turn",
          turn_id: "turn-1",
          outcome: "completed",
          started_at: at,
          ended_at: "2026-11-10T10:00:30Z",
        },
        {
          id: "rs-density",
          at,
          kind: "reasoning",
          turn_id: "turn-1",
          state: "done",
          started_at: 1_000,
          ended_at: 5_000,
          text: "Checked limiter bounds.",
        },
        {
          id: "st-density",
          at,
          kind: "steps",
          turn_id: "turn-1",
          steps: [
            {
              kind: "other",
              target: "context_injection",
              description: "Injected frozen workflow guide",
              state: "done",
            },
            {
              kind: "read",
              target: "src/app.ts",
              targets: [{ text: "src/app.ts" }],
              state: "done",
            },
            {
              kind: "edit",
              target: "src/app.ts",
              targets: [{ text: "src/app.ts" }],
              added_lines: 10,
              removed_lines: 2,
              state: "done",
            },
          ],
        },
        { ...reply, turn_id: "turn-1" },
        {
          id: "fail-density",
          at,
          kind: "marker",
          turn_id: "turn-1",
          reason: "failed",
          message: "You hit your spend cap.",
        },
      ],
    });

    const fold = screen.getByRole("button", {
      name: "Codex · Worked for 30s · 2 steps",
    });
    expect(fold.getAttribute("aria-expanded")).toBe("false");
    const count = fold.querySelector(".chat-turn-steps");
    expect(count?.textContent).toBe("2 steps");
    expect(fold.getAttribute("aria-describedby")).toBeNull();
    expect(screen.queryByText("Checked limiter bounds.")).toBeNull();

    // Error failure banner stays visible & expanded in every density mode.
    const errorBox = document.querySelector(".step-error-box");
    expect(errorBox).not.toBeNull();
    expect(errorBox?.textContent).toContain("You hit your spend cap.");

    act(() => setTranscriptDetail("summary"));
    expect(screen.queryByRole("button", { name: /Worked for 30s/ })).toBeNull();
    const summaryLine =
      document.querySelector<HTMLElement>(".chat-fold-summary");
    expect(summaryLine?.tagName).toBe("DIV");
    expect(summaryLine?.textContent).toBe("Codex · Worked for 30s");
    expect(summaryLine?.querySelector("svg")).toBeNull();
    expect(
      within(document.querySelector<HTMLElement>(".chat-col")!).getByText(
        "Added the limiter.",
      ),
    ).toBeTruthy();
    expect(document.querySelector(".step-error-box")).not.toBeNull();

    act(() => setTranscriptDetail("verbose"));
    expect(
      screen
        .getByRole("button", { name: "Codex · Worked for 30s · 2 steps" })
        .getAttribute("aria-expanded"),
    ).toBe("true");
    expect(screen.getByText("Checked limiter bounds.")).toBeTruthy();
  } finally {
    setTranscriptDetail("standard");
  }
});

test("expands edit inline diff sub-cards with typographic minus and single-row web citation pills", async () => {
  const user = userEvent.setup();
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "subcard-chat", title: "SubCards" }),
        items: [
          { ...you, turn_id: "turn-1" },
          {
            id: "st-subcards",
            at,
            kind: "steps",
            turn_id: "turn-1",
            steps: [
              {
                kind: "edit",
                target: "src/storage.rs",
                targets: [{ text: "src/storage.rs" }],
                added_lines: 56,
                removed_lines: 13,
                state: "done",
              },
              {
                kind: "web",
                target: "WAL mode",
                targets: [
                  { text: "https://sqlite.org/wal.html", scope: "WAL mode" },
                  { text: "https://docs.rs/rusqlite", scope: "busy_timeout" },
                ],
                state: "done",
              },
            ],
          },
          { ...reply, turn_id: "turn-1" },
        ],
      },
    ],
  });
  vi.spyOn(client, "fileDiff").mockResolvedValue({
    path: "src/storage.rs",
    binary: false,
    hunks: [
      {
        old_start: 40,
        old_count: 1,
        new_start: 40,
        new_count: 2,
        lines: [
          { kind: "remove", text: "    run_migrations(path)?;" },
          { kind: "add", text: "    guard_dev_workspace(path)?;" },
          { kind: "add", text: "    run_migrations(path)?;" },
        ],
      },
    ],
  });
  vi.spyOn(client, "turnChanges").mockResolvedValue({
    files: ["src/handler.rs", "src/storage.rs"].map((path) => ({
      path,
      paths: [path],
      from: null,
      diffs: [],
      incomplete: false,
    })),
    commands: [],
    incomplete: false,
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^SubCards/ }));
  await screen.findByRole("heading", { name: "SubCards" });

  fireEvent.click(screen.getByRole("button", { name: /^Edited/ }));
  expect(document.querySelector(".chat-stretch-row")).toBeNull();

  const previewEditStep = screen.getByRole("button", {
    name: /Preview Edited src\/storage\.rs, 56 lines added, 13 removed/,
  });
  const editStepRow = previewEditStep.closest(".chat-steps")!;
  expect(editStepRow.textContent).toContain("+56 \u221213");
  expect(editStepRow.textContent).not.toContain("+56 -13");

  fireEvent.click(previewEditStep);
  const inlineDiff = await screen.findByRole("region", {
    name: "Unified diff for src/storage.rs",
  });
  expect(within(inlineDiff).getAllByText("40")).toHaveLength(2);
  expect(within(inlineDiff).getByText("41")).toBeTruthy();
  const editDetails = within(
    document.getElementById(previewEditStep.getAttribute("aria-controls")!)!,
  );
  const file = editDetails.getByRole("button", { name: "Open src/storage.rs" });

  const webStep = screen.getByRole("button", { name: /^Searched the web/ });
  fireEvent.click(webStep);
  const pills = document.querySelectorAll(".web-source-pill");
  expect(pills).toHaveLength(2);
  expect(pills[0]?.textContent).toContain("sqlite.org");
  expect(pills[1]?.textContent).toContain("docs.rs");

  previewEditStep.focus();
  await user.tab();
  expect(document.activeElement).toBe(file);
  await user.keyboard("{Enter}");
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "Turn Changes", selected: true }),
  ).toBeTruthy();
  const storage = await within(panel).findByRole("heading", {
    name: "src/storage.rs",
  });
  expect(document.activeElement).toBe(storage);
  expect(client.openedFiles).toEqual([]);

  fireEvent.click(editDetails.getByRole("button", { name: /Open full diff/ }));
  expect(
    within(panel).getByRole("tab", { name: "storage.rs", selected: true }),
  ).toBeTruthy();
  expect(
    await within(panel).findByRole("region", {
      name: "Unified diff for src/storage.rs",
    }),
  ).toBeTruthy();
});

test("turn actions bar offers Copy, Save as Document, and Quote alongside the ticket result", async () => {
  clearQuoteDrafts();
  try {
    await open({
      chat: chatState({ id: "quote-chat", title: "Quote Check" }),
      items: [
        { ...you, turn_id: "turn-1" },
        {
          id: "rec-1",
          at,
          kind: "records",
          turn_id: "turn-1",
          changes: [
            {
              kind: "status",
              reference: "T-UB717",
              title: "Calm UI",
              from: "In progress",
              to: "Done",
            },
          ],
        },
        {
          ...reply,
          turn_id: "turn-1",
          text: "Completed the limiter update cleanly.",
        },
      ],
    });

    expect(screen.getByText("In progress → Done")).toBeTruthy();

    const bar = document.querySelector(".turn-actions-bar");
    expect(bar).not.toBeNull();
    expect(
      within(bar as HTMLElement).getByRole("button", { name: "Copy response" }),
    ).toBeTruthy();
    expect(
      within(bar as HTMLElement).getByRole("button", {
        name: "Save as Document",
      }),
    ).toBeTruthy();

    const quoteBtn = within(bar as HTMLElement).getByRole("button", {
      name: "Quote",
    });
    fireEvent.click(quoteBtn);
    expect(quoteDraft("quote-chat")).toHaveLength(1);
    expect(quoteDraft("quote-chat")[0]?.text).toBe(
      "Completed the limiter update cleanly.",
    );
  } finally {
    clearQuoteDrafts();
  }
});

test("a lone context Step is hidden in standard density and shown directly in verbose", async () => {
  setTranscriptDetail("standard");
  try {
    await open({
      chat: chatState({ id: "ctx-only", title: "Context Only" }),
      items: [
        { ...you, turn_id: "turn-1" },
        {
          id: "ctx-step",
          at,
          kind: "steps",
          turn_id: "turn-1",
          steps: [
            {
              kind: "other",
              target: "context_injection",
              description: "Injected workspace context",
              state: "done",
            },
          ],
        },
        { ...reply, turn_id: "turn-1" },
      ],
    });
    const context = { name: "Injected workspace context" };
    expect(screen.queryByRole("button", context)).toBeNull();
    expect(screen.queryByRole("button", { name: /Worked/ })).toBeNull();

    act(() => setTranscriptDetail("verbose"));
    expect(screen.getByRole("button", context)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Worked/ })).toBeNull();
  } finally {
    setTranscriptDetail("standard");
  }
});

test("Find in Chat reaches ReceiptRow and sub_agents_stopped marker anchors", async () => {
  const client = await open({
    chat: chatState({ id: "find-receipt-chat", title: "Receipt Search" }),
    items: [
      { ...you, turn_id: "turn-1" },
      {
        id: "rec-find",
        at,
        kind: "records",
        turn_id: "turn-1",
        changes: [
          {
            kind: "document",
            document_id: "doc-reset",
            title: "Reset guide",
          },
        ],
      },
      { ...reply, turn_id: "turn-1", text: "Done." },
      {
        id: "stop-sa-marker",
        at,
        kind: "marker",
        reason: "sub_agents_stopped",
        count: 2,
      },
    ],
  });
  expect(client).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const searchInput = await screen.findByRole("searchbox", {
    name: "Find in Chat",
  });
  fireEvent.change(searchInput, { target: { value: "Reset guide Created" } });
  expect(
    screen.getByText("Reset guide").closest("[data-chat-active-match]"),
  ).not.toBeNull();
  expect(screen.getByText("1 of 1")).toBeTruthy();

  fireEvent.change(searchInput, { target: { value: "2 sub-agents" } });
  expect(
    document.querySelector('[data-chat-search="stop-sa-marker"]'),
  ).not.toBeNull();
  expect(screen.getByText("1 of 1")).toBeTruthy();
});

test("StepDetail reports fileDiff rejections, notes baseline_missing and binary diffs, and non-submit composer buttons have type=button", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "step-err-chat",
          title: "Diff Notes",
          activity: "working",
          context: {
            used: 164_000,
            window: 200_000,
            categories: [{ name: "Messages", tokens: 100_000 }],
            compacts_at: 167_000,
            at: Date.now(),
          },
        }),
        items: [
          { ...you, turn_id: "turn-1" },
          {
            id: "st-diffs",
            at,
            kind: "steps",
            turn_id: "turn-1",
            steps: [
              {
                kind: "edit",
                target: "src/rejected.ts",
                targets: [{ text: "src/rejected.ts" }],
                state: "done",
              },
              {
                kind: "create",
                target: "src/new-file.ts",
                targets: [{ text: "src/new-file.ts" }],
                state: "done",
              },
              {
                kind: "edit",
                target: "assets/logo.png",
                targets: [{ text: "assets/logo.png" }],
                state: "done",
              },
            ],
          },
          { ...reply, turn_id: "turn-1" },
        ],
      },
    ],
  });
  vi.spyOn(client, "fileDiff").mockImplementation(async (_id, path) => {
    if (path === "src/rejected.ts") throw new Error("bridge timeout");
    if (path === "src/new-file.ts")
      return { path, binary: false, baseline_missing: true, hunks: [] };
    if (path === "assets/logo.png")
      return { path, binary: true, baseline_missing: false, hunks: [] };
    return { path, binary: false, hunks: [] };
  });

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Diff Notes/ }));
  await screen.findByRole("heading", { name: "Diff Notes" });

  // Non-submit buttons inside form.chat-composer carry explicit type="button".
  const composerForm = document.querySelector("form.chat-composer")!;
  expect(
    composerForm.querySelector("[data-context-count]")?.getAttribute("type"),
  ).toBe("button");
  expect(
    within(composerForm as HTMLElement)
      .getByRole("button", { name: "Stop" })
      .getAttribute("type"),
  ).toBe("button");
  fireEvent.change(
    within(composerForm as HTMLElement).getByRole("textbox", {
      name: /Queue for/,
    }),
    { target: { value: "Follow up" } },
  );
  expect(
    within(composerForm as HTMLElement)
      .getByRole("button", { name: "More ways to send" })
      .getAttribute("type"),
  ).toBe("button");

  fireEvent.click(
    screen.getByRole("button", { name: "Edited 2 files and created 1 file" }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: /Preview Edited src\/rejected\.ts/ }),
  );
  const alert = await screen.findByRole("alert");
  expect(alert.className).toContain("chat-fine");
  expect(alert.textContent).toContain("Couldn't load the diff");

  fireEvent.click(
    screen.getByRole("button", { name: /Preview Created src\/new-file\.ts/ }),
  );
  expect(
    await screen.findByText("No previous version is available for this diff."),
  ).toBeTruthy();
  expect(
    screen.getAllByRole("button", { name: "Open src/new-file.ts" }),
  ).toHaveLength(2);

  fireEvent.click(
    screen.getByRole("button", { name: /Preview Edited assets\/logo\.png/ }),
  );
  expect(await screen.findByText("Binary file changed.")).toBeTruthy();
  expect(
    screen.getAllByRole("button", { name: "Open assets/logo.png" }),
  ).toHaveLength(2);
});

test("opens the exact ticket from the compact result row in the Chat inspector", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "receipt-card-chat", title: "Receipt Card" }),
        items: [
          { ...you, turn_id: "turn-1" },
          {
            id: "rec-1",
            at,
            kind: "records",
            turn_id: "turn-1",
            changes: [
              {
                kind: "status",
                reference: "T-UB692",
                title: "Guard dev workspace DB",
                from: "Todo",
                to: "In review",
              },
            ],
          },
          { ...reply, turn_id: "turn-1" },
        ],
      },
    ],
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "show_ticket") {
      return ticketFor("T-UB692", {
        title: "Guard dev workspace DB",
        status: "In review",
      });
    }
    return null;
  });

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads
          primed={{
            ticket: ticketFor("T-UB692", {
              title: "Guard dev workspace DB",
              status: "In review",
            }),
          }}
        >
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(await screen.findByRole("button", { name: /^Receipt Card/ }));
  await screen.findByRole("heading", { name: "Receipt Card" });

  const card = screen.getByRole("button", { name: "Open T-UB692" });
  expect(within(card).getByText("Guard dev workspace DB")).toBeTruthy();
  expect(within(card).getByText("Todo → In review")).toBeTruthy();
  fireEvent.click(card);
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "T-UB692", selected: true }),
  ).toBeTruthy();
});

test("visual card Send to Chat populates composer draft without auto-submitting", async () => {
  const visualJson = JSON.stringify({
    title: "Smoke Metrics",
    kpis: [{ label: "Suites", value: "18" }],
    prompt: "Run follow-up verification on T-UB692.",
  });
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "visual-draft-chat", title: "Visual Draft" }),
        items: [
          { ...you, turn_id: "turn-1" },
          {
            ...reply,
            turn_id: "turn-1",
            text: ["```visual", visualJson, "```"].join("\n"),
          },
        ],
      },
    ],
  });
  const sendSpy = vi.spyOn(client, "send");

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(await screen.findByRole("button", { name: /^Visual Draft/ }));
  await screen.findByText("Smoke Metrics");

  fireEvent.click(screen.getByRole("button", { name: "Send to Chat" }));
  expect(draftOf(client, "visual-draft-chat").snapshot().text).toBe(
    "Run follow-up verification on T-UB692.",
  );
  const input = document.querySelector<HTMLTextAreaElement>(
    ".chat-composer textarea",
  );
  expect(input?.value).toBe("Run follow-up verification on T-UB692.");
  expect(sendSpy).not.toHaveBeenCalled();
});

test("2-up PNG and PDF proof grid in assistant response opens Preview tab in Artifact inspector", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "resolve_attachment_uri") {
      const target = (args as { uri?: string }).uri ?? "";
      if (target.endsWith("att-pdf")) {
        return {
          id: "att-pdf",
          display_name: "audit-report.pdf",
          original_filename: "audit-report.pdf",
          size_bytes: 4096,
          kind: "local_snapshot",
          locator: "att-pdf/audit-report.pdf",
        };
      }
    }
    return null;
  });
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "proof-chat", title: "Proof Grid" }),
        items: [
          { ...you, turn_id: "turn-1" },
          {
            ...reply,
            turn_id: "turn-1",
            text: [
              "![Before](before.png)",
              "",
              "[Audit PDF](ticketd://attachment/workspace/att-pdf)",
            ].join("\n"),
          },
        ],
      },
    ],
  });
  vi.spyOn(client, "readLocalImage").mockResolvedValue(
    "data:image/png;base64,YmVmb3Jl",
  );

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(await screen.findByRole("button", { name: /^Proof Grid/ }));
  await screen.findByRole("heading", { name: "Proof Grid" });

  await waitFor(() => {
    const grid = document.querySelector(".rich-media-group .rich-media-grid");
    expect(grid).not.toBeNull();
    expect(within(grid as HTMLElement).getByText("PNG")).toBeTruthy();
    expect(
      [...(grid as HTMLElement).querySelectorAll(".rich-media-badge")].map(
        (el) => el.textContent,
      ),
    ).toEqual(["PNG", "PDF"]);
  });

  fireEvent.click(screen.getByRole("button", { name: "Open Audit PDF" }));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "Audit PDF", selected: true }),
  ).toBeTruthy();
});

test("T-AX238: assistant turn with git commit step renders Commit Receipt Card, opens Changes diff, and runs Open PR ↗", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-git-turn",
          title: "Git Commit Card Chat",
          folder: {
            path: "/repo/ticketd",
            missing: false,
            managed: false,
            branch: { kind: "branch", name: "chat-7277" },
          },
        }),
        items: [
          { ...you, turn_id: "turn-1" },
          {
            id: "steps-git",
            at,
            kind: "steps",
            turn_id: "turn-1",
            steps: [
              {
                kind: "edit",
                state: "done",
                target: "src/storage.rs",
                targets: [{ text: "src/storage.rs" }],
                added_lines: 42,
                removed_lines: 8,
              },
              {
                kind: "run",
                state: "done",
                target: 'git commit -m "perf: enable WAL checkpoint"',
                command: 'git commit -m "perf: enable WAL checkpoint"',
                output:
                  "[chat-7277 a4f2c91] perf: enable WAL checkpoint\n 1 file changed, 42 insertions(+), 8 deletions(-)",
                exit_code: 0,
              },
              {
                kind: "run",
                state: "done",
                target: "cargo test",
                command: "cargo test",
                result: "passed",
                exit_code: 0,
              },
            ],
          },
          {
            id: "files-1",
            at,
            kind: "files",
            turn_id: "turn-1",
            state: "ended",
            files: [
              {
                path: "src/storage.rs",
                open_path: "/repo/ticketd/src/storage.rs",
                kind: "modified",
                confirmed: true,
                added_lines: 42,
                removed_lines: 8,
              },
            ],
          },
          { ...reply, turn_id: "turn-1" },
        ],
      },
    ],
    gitStatus: {
      "c-git-turn": {
        is_git_repo: true,
        branch: "chat-7277",
        detached: false,
        ahead: 1,
        behind: 0,
        dirty_count: 0,
        staged_count: 0,
        pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
      },
    },
  });
  const readCommit = vi.spyOn(client, "turnChanges").mockResolvedValue({
    files: [
      {
        path: "src/storage.rs",
        paths: ["src/storage.rs"],
        from: null,
        incomplete: false,
        diffs: [],
      },
    ],
    commands: [],
    incomplete: false,
  });
  const openPrSpy = vi.spyOn(client, "gitOpenPr");

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: /^Git Commit Card Chat/ }),
  );
  await screen.findByRole("heading", { name: "Git Commit Card Chat" });

  const card = await screen.findByRole("article", { name: "Commit a4f2c91" });
  const commit = within(card).getByRole("button", {
    name: /perf: enable WAL checkpoint.*a4f2c91.*\+42.*−8/,
    expanded: false,
  });
  fireEvent.click(commit);
  expect(within(card).getByText("↑1")).toBeTruthy();
  expect(within(card).getByText(/passed/)).toBeTruthy();

  fireEvent.click(within(card).getByRole("button", { name: "Open PR ↗" }));
  await waitFor(() => {
    expect(openPrSpy).toHaveBeenCalledWith("c-git-turn", "chat-7277");
  });

  fireEvent.click(within(card).getByRole("button", { name: "View diff" }));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "Commit a4f2c91", selected: true }),
  ).toBeTruthy();
  expect(
    await within(panel).findByRole("heading", { name: /storage\.rs/ }),
  ).toBeTruthy();
  expect(readCommit).toHaveBeenCalledWith(
    "c-git-turn",
    null,
    expect.stringMatching(/^commit:a4f2c91/),
  );
});

test("finished turn summary line uses harness name, counts failed sub-agents in red, folds finished work, keeps live/receipt/note rows, and preserves turn order (T-UB956)", async () => {
  setTranscriptDetail("standard");
  const { readFileSync } = await import("node:fs");
  const { resolve } = await import("node:path");
  const chatsRoles = readFileSync(
    resolve(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  );
  try {
    await open({
      chat: chatState({
        id: "fold-summary-chat",
        title: "Payment retries",
        harness: { id: "antigravity", name: "Antigravity" },
        folder: { path: "/work", name: "work" },
        sub_agents: [
          {
            id: "sa-done-1",
            native_id: "sa-done-1",
            title: "Check retry key",
            type: "Explore",
            model: "Gemini Flash",
            status: "completed",
            started_at: "2026-11-10T10:00:10Z",
            ended_at: "2026-11-10T10:00:40Z",
            steps_count: 2,
            files_changed: 0,
            runs: 2,
            capabilities: {
              brief: true,
              text: true,
              reasoning: true,
              model: true,
              end: true,
              stop: false,
              resume: false,
              direct_message: false,
            },
          },
          {
            id: "sa-done-2",
            native_id: "sa-done-2",
            title: "Check ledger",
            type: "Explore",
            model: "Gemini Flash",
            status: "completed",
            started_at: "2026-11-10T10:00:12Z",
            ended_at: "2026-11-10T10:00:50Z",
            steps_count: 3,
            files_changed: 0,
            runs: 1,
            capabilities: {
              brief: true,
              text: true,
              reasoning: true,
              model: true,
              end: true,
              stop: false,
              resume: false,
              direct_message: false,
            },
          },
          {
            id: "sa-fail",
            native_id: "sa-fail",
            title: "Check receipt email",
            type: "Explore",
            model: "Gemini Flash",
            status: "failed",
            detail: "Rate limit hit.",
            started_at: "2026-11-10T10:00:15Z",
            ended_at: "2026-11-10T10:00:55Z",
            steps_count: 1,
            files_changed: 0,
            runs: 1,
            capabilities: {
              brief: true,
              text: true,
              reasoning: true,
              model: true,
              end: true,
              stop: false,
              resume: false,
              direct_message: false,
            },
          },
          {
            id: "sa-live",
            native_id: "sa-live",
            title: "Watch webhook",
            type: "Explore",
            model: "Gemini Flash",
            status: "running",
            started_at: "2026-11-10T10:00:20Z",
            steps_count: 1,
            files_changed: 0,
            runs: 1,
            background: true,
            capabilities: {
              brief: true,
              text: true,
              reasoning: true,
              model: true,
              end: true,
              stop: false,
              resume: false,
              direct_message: false,
            },
          },
        ],
        background_tasks: [
          {
            id: "task-done",
            native_id: "native-task-done",
            kind: "command",
            state: "completed",
            title: "Run unit tests",
            tool_id: "bg-done",
            started_at: at,
            ended_at: at,
            elapsed_ms: 4_000,
            stoppable: false,
            output_available: false,
            output_source: "none",
          },
          {
            id: "task-live",
            native_id: "native-task-live",
            kind: "monitor",
            state: "running",
            title: "Watch logs",
            tool_id: "bg-live",
            started_at: at,
            elapsed_ms: 4_000,
            stoppable: false,
            output_available: false,
            output_source: "none",
          },
        ],
      }),
      items: [
        { ...you, turn_id: "t1" },
        {
          id: "turn:t1",
          at,
          kind: "turn",
          turn_id: "t1",
          started_at: "2026-11-10T10:00:00Z",
          ended_at: "2026-11-10T10:04:12Z",
          outcome: "completed",
        },
        {
          id: "s-main",
          at,
          kind: "steps",
          turn_id: "t1",
          steps: [
            {
              kind: "other",
              target: "context_injection",
              description: "Injected frozen guide",
              state: "done",
            },
            {
              kind: "read",
              target: "src/retry.ts",
              targets: [{ text: "src/retry.ts" }],
              state: "done",
            },
            {
              kind: "run",
              target: "npm test",
              command: "npm test",
              state: "failed",
            },
          ],
        },
        {
          id: "bg-done",
          at,
          kind: "steps",
          turn_id: "t1",
          steps: [
            {
              kind: "run",
              target: "npm run unit",
              command: "npm run unit",
              state: "done",
            },
          ],
        },
        {
          id: "bg-live",
          at,
          kind: "steps",
          turn_id: "t1",
          steps: [
            {
              kind: "run",
              target: "tail -f app.log",
              command: "tail -f app.log",
              state: "done",
            },
          ],
        },
        {
          id: "prog-1",
          at,
          kind: "response",
          turn_id: "t1",
          text: "Reading retry handler.",
          state: "complete",
        },
        {
          id: "sa-row-1a",
          at,
          kind: "sub_agent",
          turn_id: "t1",
          sub_agent: "sa-done-1",
          run: 1,
          status: "completed",
          started_at: "2026-11-10T10:00:10Z",
          ended_at: "2026-11-10T10:00:25Z",
        },
        {
          id: "sa-row-1b",
          at,
          kind: "sub_agent",
          turn_id: "t1",
          sub_agent: "sa-done-1",
          run: 2,
          status: "completed",
          started_at: "2026-11-10T10:00:26Z",
          ended_at: "2026-11-10T10:00:40Z",
        },
        {
          id: "sa-row-2",
          at,
          kind: "sub_agent",
          turn_id: "t1",
          sub_agent: "sa-done-2",
          run: 1,
          status: "completed",
          started_at: "2026-11-10T10:00:12Z",
          ended_at: "2026-11-10T10:00:50Z",
        },
        {
          id: "sa-row-3",
          at,
          kind: "sub_agent",
          turn_id: "t1",
          sub_agent: "sa-fail",
          run: 1,
          status: "failed",
          detail: "Rate limit hit.",
          started_at: "2026-11-10T10:00:15Z",
          ended_at: "2026-11-10T10:00:55Z",
        },
        {
          id: "sa-row-4",
          at,
          kind: "sub_agent",
          turn_id: "t1",
          sub_agent: "sa-live",
          run: 1,
          status: "running",
          started_at: "2026-11-10T10:00:20Z",
        },
        {
          id: "q-1",
          at,
          kind: "request",
          turn_id: "t1",
          request: "question",
          title: "Retry mode?",
          options: [],
          free_text: false,
          answer: "Fail open",
          state: "answered",
        },
        {
          id: "note-1",
          at,
          kind: "marker",
          turn_id: "t1",
          reason: "note",
          message: "Continued by ticketd after restart.",
        },
        {
          id: "files-t1",
          at,
          kind: "files",
          turn_id: "t1",
          state: "ended",
          files: [
            {
              path: "src/retry.ts",
              open_path: "/work/src/retry.ts",
              kind: "modified",
              added_lines: 7,
              removed_lines: 2,
              confirmed: true,
            },
          ],
        },
        {
          id: "rec-t1",
          at,
          kind: "records",
          turn_id: "t1",
          changes: [
            {
              kind: "status",
              reference: "T-UB956",
              title: "Fold turn",
              from: "In progress",
              to: "In review",
            },
          ],
        },
        {
          id: "final-1",
          at,
          kind: "response",
          turn_id: "t1",
          text: "The retry is safe.",
          state: "complete",
        },
      ],
    });

    const foldBtn = screen.getByRole("button", {
      name: "Read 1 file, ran 2 commands and changed T-UB956 · 2 failed",
    });
    expect(foldBtn.getAttribute("aria-expanded")).toBe("false");
    expect(foldBtn.getAttribute("aria-description")).toBe(
      "Antigravity · Worked for 4m 12s · 4 steps · 4 sub-agents",
    );
    expect(
      foldBtn.querySelector(".chat-turn-failed")?.textContent?.trim(),
    ).toBe("· 2 failed");
    expect(chatsRoles).toMatch(
      /\.chat-turn-failed\s*\{[^}]*color:\s*var\(--error-foreground\)/,
    );
    const timeEl = foldBtn.parentElement?.querySelector("time");
    expect(timeEl?.dateTime).toBe(at);
    expect(foldBtn.querySelector("time")).toBeNull();
    // No duplicate harness name above the final answer.
    expect(document.querySelector(".chat-reply-author")).toBeNull();

    // Folded by default: intermediate note, steps, finished sub-agents, and finished background task are hidden.
    expect(screen.queryByText("Reading retry handler.")).toBeNull();
    expect(screen.queryByText("Check retry key")).toBeNull();
    expect(screen.queryByText("Check ledger")).toBeNull();
    expect(screen.queryByText("Check receipt email")).toBeNull();
    expect(
      screen.queryByRole("button", { name: /^Background task, completed/ }),
    ).toBeNull();

    // Visible outside the fold: answer, answered question, ticketd note, running sub-agent, running background task.
    const answerEl = screen.getByText("The retry is safe.");
    expect(screen.getByText("Answered · Fail open")).toBeTruthy();
    expect(
      screen.getByText("Continued by ticketd after restart."),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /^Sub-agent Watch webhook/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /^Background task, monitoring/ }),
    ).toBeTruthy();

    // Exact turn order: summary line -> answer -> changed files -> record changes -> actions.
    const results = within(screen.getByRole("group", { name: "Turn results" }));
    const filesEl = results.getByRole("button", {
      name: /1 file changed/,
    });
    expect(within(filesEl).getByText("+7 −2")).toBeTruthy();
    const recordsEl = results.getByRole("button", { name: "Open T-UB956" });
    expect(within(recordsEl).getByText("In progress → In review")).toBeTruthy();
    const actionsEl = screen.getByRole("button", { name: "Copy response" });
    const follows = (a: Element, b: Element) =>
      Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
    expect(follows(foldBtn, answerEl)).toBe(true);
    expect(follows(answerEl, filesEl)).toBe(true);
    expect(follows(filesEl, recordsEl)).toBe(true);
    expect(follows(recordsEl, actionsEl)).toBe(true);

    // Clicking unfolds everything in place (both runs of the resumed sub-agent show inside the fold).
    fireEvent.click(foldBtn);
    expect(foldBtn.getAttribute("aria-expanded")).toBe("true");
    expect(foldBtn.textContent).toBe(
      "Antigravity · Worked for 4m 12s · 4 steps · 4 sub-agents · 1 failed",
    );
    expect(screen.getByText("Reading retry handler.")).toBeTruthy();
    expect(
      screen.getAllByRole("button", { name: /^Sub-agent Check retry key/ }),
    ).toHaveLength(2);
    expect(
      screen.getByRole("button", { name: /^Sub-agent Check receipt email/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /^Background task, completed/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /^Sub-agent Watch webhook/ }),
    ).toBeTruthy();
    // Unfolded progress notes do not repeat the harness name either.
    expect(document.querySelector(".chat-reply-author")).toBeNull();

    // Summary mode shows name, elapsed time, and failed sub-agent count with nothing to open,
    // while keeping the answer, receipt, note, and still-running work visible.
    act(() => setTranscriptDetail("summary"));
    expect(
      screen.queryByRole("button", {
        name: /Worked for 4m 12s|Read 1 file, ran 2 commands and changed T-UB956/,
      }),
    ).toBeNull();
    const summaryEl = document.querySelector<HTMLElement>(".chat-fold-summary");
    expect(summaryEl?.textContent).toBe(
      "Antigravity · Worked for 4m 12s · 1 failed",
    );
    expect(summaryEl?.querySelector(".chat-turn-failed")?.textContent).toBe(
      "1 failed",
    );
    expect(summaryEl?.querySelector("svg")).toBeNull();
    expect(screen.getByText("The retry is safe.")).toBeTruthy();
    expect(screen.getByText("Answered · Fail open")).toBeTruthy();
    expect(
      screen.getByText("Continued by ticketd after restart."),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /^Sub-agent Watch webhook/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /^Background task, monitoring/ }),
    ).toBeTruthy();
    expect(screen.queryByText("Reading retry handler.")).toBeNull();
    expect(screen.queryByText("Check retry key")).toBeNull();
    expect(
      screen.queryByRole("button", { name: /^Background task, completed/ }),
    ).toBeNull();
  } finally {
    setTranscriptDetail("standard");
  }
});

test("only the newest answer keeps turn actions visible; older answers reveal on hover, focus, or touch (T-UB956)", async () => {
  const { readFileSync } = await import("node:fs");
  const { resolve } = await import("node:path");
  const chatsRoles = readFileSync(
    resolve(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  );
  const client = await open({
    chat: chatState({ id: "actions-vis", title: "Actions visibility" }),
    items: [
      { ...you, id: "u1", turn_id: "t1", text: "First question" },
      {
        id: "turn:t1",
        at,
        kind: "turn",
        turn_id: "t1",
        started_at: "2026-11-10T10:00:00Z",
        ended_at: "2026-11-10T10:00:30Z",
        outcome: "completed",
      },
      {
        id: "r1",
        at,
        kind: "response",
        turn_id: "t1",
        text: "First answer.",
        state: "complete",
      },
      { ...you, id: "u2", turn_id: "t2", text: "Second question" },
      {
        id: "turn:t2",
        at,
        kind: "turn",
        turn_id: "t2",
        started_at: "2026-11-10T10:01:00Z",
        ended_at: "2026-11-10T10:01:40Z",
        outcome: "completed",
      },
      {
        id: "r2",
        at,
        kind: "response",
        turn_id: "t2",
        text: "Second answer.",
        state: "complete",
      },
    ],
  });

  const bars = () =>
    Array.from(document.querySelectorAll<HTMLElement>(".turn-actions-bar"));
  expect(bars()).toHaveLength(2);
  expect(bars()[0]?.hasAttribute("data-quiet")).toBe(true);
  expect(bars()[1]?.hasAttribute("data-quiet")).toBe(false);

  // While a newer turn runs with no final answer yet, the second answer stays newest.
  act(() => {
    client.push("actions-vis", {
      ...you,
      id: "u3",
      turn_id: "t3",
      text: "Third question",
    });
    client.push("actions-vis", {
      id: "turn:t3",
      at,
      kind: "turn",
      turn_id: "t3",
      started_at: "2026-11-10T10:02:00Z",
      outcome: "active",
    });
    client.patch("actions-vis", { activity: "working" });
  });
  expect(bars()).toHaveLength(2);
  expect(bars()[0]?.hasAttribute("data-quiet")).toBe(true);
  expect(bars()[1]?.hasAttribute("data-quiet")).toBe(false);

  // Older bars hide with opacity: 0 (never display: none) so Tab focus reveals them,
  // and stay visible on hover, focus-within, and touch pointers (@media (hover: none)).
  expect(chatsRoles).toMatch(
    /\.turn-actions-bar\[data-quiet\]\s*\{[^}]*opacity:\s*0/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-turn-unit:hover\s+\.turn-actions-bar\[data-quiet\][\s\S]*?\.chat-turn-unit:focus-within\s+\.turn-actions-bar\[data-quiet\][\s\S]*?opacity:\s*1/,
  );
  expect(chatsRoles).toMatch(
    /@media\s*\(hover:\s*none\)\s*\{\s*\.turn-actions-bar\[data-quiet\]\s*\{\s*opacity:\s*1;/,
  );
});
