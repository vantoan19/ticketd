// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useSyncExternalStore } from "react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
import { StatusLineRegion } from "@/components/ui/status-line";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { KeptPictures } from "@/features/chats/KeptPictures";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import {
  ChatClientContext,
  transcriptItemSchema,
} from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { isPlainApproval } from "@/features/chats/model";
import { QuestionDrafts } from "@/features/chats/question-drafts";
import { fakeClient } from "@/features/tabs/browser/agent/fake-client";
import { AgentBrowserClientContext } from "@/features/tabs/browser/agent/store";
import { TestReads } from "@/lib/workspace-reads/testing";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

// As the host sends it.
const question = transcriptItemSchema.parse({
  kind: "request",
  id: "site-1",
  at: "2026-12-31T10:00:00Z",
  request: "approval",
  title: "Codex wants to use localhost:5173 in a browser",
  reason: "To check that a new title is saved.",
  options: [
    { id: "allow", label: "Allow for this task", approval_scope: "allow_once" },
    {
      id: "always_allow",
      label: "Always allow here",
      approval_scope: "allow_always",
    },
    { id: "deny", label: "Don't allow", approval_scope: "deny_once" },
  ],
  state: "pending",
  browser_site: { origin: "http://localhost:5173", asker: "Codex" },
});
if (question.kind !== "request") throw new Error("Expected a request");

/** The same question as the host asks it where pictures can be allowed. */
const withPictures = {
  ...question,
  options: [
    ...question.options,
    {
      id: "allow_pictures",
      label: "Allow for this task, with pictures",
      approval_scope: "allow_once" as const,
    },
    {
      id: "always_allow_pictures",
      label: "Always allow here, with pictures",
      approval_scope: "allow_always" as const,
    },
  ],
};

function Dock({
  request,
  drafts,
  onAnswer,
}: {
  request: typeof withPictures;
  drafts: QuestionDrafts;
  onAnswer: () => Promise<void>;
}) {
  const answerDrafts = useSyncExternalStore(drafts.subscribe, drafts.snapshot);
  return (
    <ActivityDock
      chat={chatState({ id: "c1", title: "Chat", activity: "waiting" })}
      requests={[request]}
      onAnswer={onAnswer}
      answerDrafts={answerDrafts}
      questionDrafts={drafts}
      onLeave={() => {}}
    />
  );
}

function card(request: typeof withPictures, drafts = new QuestionDrafts()) {
  const answer = vi.fn(async () => {});
  const view = render(
    <ChatClientContext value={createMockChatClient()}>
      <Dock request={request} drafts={drafts} onAnswer={answer} />
    </ChatClientContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: /^Look only/ }));
  return Object.assign(answer, { unmount: view.unmount });
}

test("pictures that were switched off stay off when the card comes back", () => {
  const drafts = new QuestionDrafts();
  const first = card(withPictures, drafts);
  fireEvent.click(screen.getByRole("switch"));
  first.unmount();
  card(withPictures, drafts);
  expect(screen.getByRole("switch").getAttribute("aria-checked")).toBe("false");
});

test.each([
  ["allow_pictures", true, "mouse", /Allow for this task/],
  ["always_allow_pictures", true, "mouse", /Always allow here/],
  ["allow", false, "mouse", /Allow for this task/],
  ["allow_pictures", true, "1", /Allow for this task/],
  ["always_allow", false, "2", /Always allow here/],
  ["deny", true, "mouse", /Don't allow/],
  ["deny", false, "3", /Don't allow/],
])("%s is the answer with pictures %s, by %s", (option, pictures, by, name) => {
  const answer = card(withPictures);
  const toggle = screen.getByRole("switch", {
    name: "Codex gets pictures of the page",
  });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  if (!pictures) fireEvent.click(toggle);
  // The two buttons stay as they are.
  expect(
    screen.queryByRole("button", { name: /(task|here), with pictures/ }),
  ).toBeNull();
  const choice = screen.getByRole("button", { name });
  if (by === "mouse") fireEvent.click(choice, { detail: 1 });
  else fireEvent.keyDown(choice, { key: by });
  expect(answer).toHaveBeenCalledExactlyOnceWith("site-1", {
    option_id: option,
  });
});

test("the closed card says whether a yes covers pictures", () => {
  card(withPictures);
  screen.getByRole("button", { name: "Look only, with pictures" });
  fireEvent.click(screen.getByRole("switch"));
  screen.getByRole("button", { name: "Look only" });
});

test("a question without the choices for pictures has no switch", () => {
  card(question as typeof withPictures);
  screen.getByRole("button", { name: "Look only" });
  expect(screen.queryByRole("switch")).toBeNull();
});

test("a question about a site is answered like one about access", () => {
  const answer = vi.fn(async () => {});
  render(
    <ChatClientContext value={createMockChatClient()}>
      <ActivityDock
        chat={chatState({ id: "c1", title: "Chat", activity: "waiting" })}
        requests={[question]}
        onAnswer={answer}
        questionDrafts={new QuestionDrafts()}
        onLeave={() => {}}
      />
    </ChatClientContext>,
  );

  const what = screen.getByRole("button", { name: "Look only" });
  expect(what.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("list")).toBeNull();
  fireEvent.click(what);
  expect(
    screen.getAllByRole("listitem").map((line) => line.textContent),
  ).toEqual([
    "It can’t click, type or save.",
    "Everything this Chat’s agent runs shares it.",
  ]);

  const choice = (name: RegExp) => screen.getByRole("button", { name });
  expect(
    [/Don't allow/, /Always allow here/, /Allow for this task/].map((name) => [
      choice(name).getAttribute("aria-keyshortcuts"),
      choice(name).getAttribute("data-variant"),
      choice(name).closest("[class^='ui-footer-']")?.className,
    ]),
  ).toEqual([
    ["3", "ghost-destructive", "ui-footer-leading"],
    ["2", "outline", "ui-footer-trailing"],
    ["1", "default", "ui-footer-trailing"],
  ]);

  // The second click of a double-click was meant for the card before this one.
  fireEvent.click(choice(/Allow for this task/), { detail: 2 });
  expect(answer).not.toHaveBeenCalled();
  fireEvent.click(choice(/Always allow here/), { detail: 1 });
  expect(answer).toHaveBeenCalledExactlyOnceWith("site-1", {
    option_id: "always_allow",
  });
  // Nowhere else offers buttons that would answer it without these words.
  expect(isPlainApproval(question)).toBe(false);
});

test("a question about a site that is over says what was asked", async () => {
  const over = (id: string, state: "answered" | "expired", outcome?: string) =>
    transcriptItemSchema.parse({ ...question, id, state, outcome });
  render(
    <ChatClientContext
      value={createMockChatClient({
        chats: [
          {
            chat: chatState({ id: "c1", title: "Site chat" }),
            items: [
              over("site-1", "answered", "You chose Always allow"),
              over("site-2", "expired"),
            ],
          },
        ],
      })}
    >
      <ChatProvider>
        <StatusLineRegion>
          <TestReads>
            <ChatsView />
          </TestReads>
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Site chat/ }));

  for (const words of ["You chose Always allow", "Expired"])
    expect(
      await screen.findByText(
        `${words} · Codex wants to use localhost:5173 in a browser`,
      ),
    ).toBeTruthy();
});

test("a question about keeping pictures shows them, with Keep and Don't keep", async () => {
  const keep = transcriptItemSchema.parse({
    kind: "request",
    id: "keep-1",
    at: "2026-12-31T10:00:00Z",
    request: "approval",
    title: "Codex wants to keep 2 pictures of localhost:5173",
    reason:
      "They would become Files on T-12 Save, stay after the task, and sync with your Workspace.",
    options: [
      { id: "keep", label: "Keep", approval_scope: "allow_once" },
      { id: "deny", label: "Don't keep", approval_scope: "deny_once" },
    ],
    state: "pending",
    browser_keep: { request: "2f1f3c8e-4a8e-4a4a-9b0a-0d0f4f6f1c11" },
  });
  if (keep.kind !== "request") throw new Error("Expected a request");
  const answer = vi.fn(async () => {});
  const { client } = fakeClient();
  client.askedPictures.mockResolvedValue(["aaaa", "bbbb"]);
  render(
    <ChatClientContext value={createMockChatClient()}>
      <AgentBrowserClientContext value={client}>
        <ActivityDock
          chat={chatState({ id: "c1", title: "Chat", activity: "waiting" })}
          requests={[keep]}
          onAnswer={answer}
          questionDrafts={new QuestionDrafts()}
          onLeave={() => {}}
        />
      </AgentBrowserClientContext>
    </ChatClientContext>,
  );
  screen.getByText(/would become Files/);
  await screen.findByRole("img", { name: "Picture 2 of 2" });
  expect(client.askedPictures).toHaveBeenCalledWith(keep.browser_keep?.request);
  fireEvent.click(screen.getByRole("button", { name: /^Keep/ }), { detail: 1 });
  expect(answer).toHaveBeenCalledExactlyOnceWith("keep-1", {
    option_id: "keep",
  });
  // Nowhere else offers buttons that would answer it without these words.
  expect(isPlainApproval(keep)).toBe(false);
});

test("a question whose pictures can't be shown says so", async () => {
  const { client } = fakeClient();
  client.askedPictures.mockRejectedValue(new Error("gone"));
  render(
    <AgentBrowserClientContext value={client}>
      <KeptPictures request="2f1f3c8e-4a8e-4a4a-9b0a-0d0f4f6f1c11" />
    </AgentBrowserClientContext>,
  );
  await screen.findByText("ticketd can’t show the pictures here.");
});
