import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { QuestionDrafts } from "@/features/chats/question-drafts";
import type { PendingRequest } from "@/features/chats/model";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { Inbox } from "@/features/tickets/Inbox";
import { TestReads } from "@/lib/workspace-reads/testing";
import { InboxAttentionContext } from "@/features/tickets/use-inbox-attention";
import {
  ChatClientContext,
  chatSummarySchema,
  type RequestPart,
} from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import "@/features/chats/chats.css";

const questions = [
  {
    id: "notes",
    title: "Draft release notes",
    prompt: "Draft the release notes for the new keyboard shortcuts.",
    response:
      "I found the changes to navigation and search. I can tailor the examples to your readers.",
    subject: "Who should the notes address?",
    choices: ["Customers", "Support team"],
  },
  {
    id: "checks",
    title: "Review keyboard checks",
    prompt: "Check keyboard navigation through the release checklist.",
    response: "I have two window sizes to verify before the review.",
    subject: "Which layout should I check first?",
    choices: ["Narrow", "Wide"],
  },
];
type Topic = (typeof questions)[number];
type RequestExample =
  | "question"
  | "multiple questions"
  | "choose several"
  | "split approval"
  | "described approval";

const isApprovalExample = (example: RequestExample) =>
  example === "split approval" || example === "described approval";

const noteChanges: RequestPart = {
  id: "changes",
  prompt: "Which changes should the notes cover?",
  multi_select: true,
  options: [
    {
      id: "Keyboard shortcuts",
      label: "Keyboard shortcuts",
      description:
        "Explain the new shortcuts for moving between the workspace, Inbox and Chats. Include how to get back to the list after reading a result.",
    },
    { id: "Search", label: "Search" },
  ],
};
type AnswerMode = "immediate" | "pending" | "fail once";
const approvalOptions = [
  { id: "once", label: "Allow once", approval_scope: "allow_once" },
  {
    id: "session",
    label: "Allow for this session",
    approval_scope: "allow_for_session",
  },
  { id: "deny", label: "Deny", approval_scope: "deny_once" },
] satisfies PendingRequest["options"];
const approvalTopic: Topic = {
  id: "lint",
  title: "Check the release notes",
  prompt: "Lint the release notes before publishing.",
  response: "I found a local script that checks headings and links.",
  subject: "Run the release note checks",
  choices: [],
};
const at = "2026-12-14T12:00:00Z";

/** Unmounts after the reads above it have stopped listening to the bridge. */
function ClearMocksLast() {
  useEffect(() => () => clearMocks(), []);
  return null;
}

export function InboxChat({
  start,
  example = "question",
  answerMode = "immediate",
}: {
  start: "inbox" | "chat";
  example?: RequestExample;
  answerMode?: AnswerMode;
}) {
  const topics = isApprovalExample(example)
    ? [approvalTopic, ...questions]
    : questions;
  const [drafts] = useState(() => new QuestionDrafts());
  const [client] = useState(() => createMockChatClient());
  const [replies, setReplies] = useState<Record<string, string>>({});
  const [unread, setUnread] = useState<Record<string, boolean>>({});
  const mark = async (id: string, next: boolean) => {
    setUnread((prev) => ({ ...prev, [id]: next }));
  };
  const [active, setActive] = useState<Topic | null>(
    start === "chat" ? topics[0]! : null,
  );
  const view = useRef<HTMLDivElement>(null);
  const returning = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!active && returning.current) {
      const root = view.current;
      const entries = Array.from(
        root?.querySelectorAll<HTMLButtonElement>(".inbox-ticket") ?? [],
      );
      const title = returning.current;
      const target =
        entries.find((entry) => entry.textContent?.startsWith(title)) ??
        entries[0] ??
        root;
      target?.focus({ preventScroll: true });
      returning.current = null;
    }
  }, [active]);
  useLayoutEffect(() => {
    mockIPC((command) =>
      command === "sync_conflicts" || command === "sync_notices"
        ? []
        : undefined,
    );
  }, []);
  const waiting = topics
    .filter((topic) => !replies[topic.id])
    .map(({ title, id, subject }) =>
      chatSummarySchema.parse({
        id,
        title,
        harness_id: "codex",
        harness_name: "Codex",
        tickets: [],
        retention: "active",
        activity: "waiting",
        needs_you: true,
        created_at: at,
        updated_at: at,
        status: {
          rank: id === approvalTopic.id ? "approval" : "question",
          unseen: unread[id] ?? false,
          word: id === approvalTopic.id ? "Approval" : "Question",
          detail: subject,
        },
        muted: false,
      }),
    );
  return (
    <>
      <ChatClientContext
        value={{
          ...client,
          markRead: (id) => mark(id, false),
          markUnread: (id) => mark(id, true),
        }}
      >
        <ChatFeatureContext
          value={{
            overview: { ...NO_CHAT_OVERVIEW, needs_you: waiting.length },
            revision: 0,
            openRequest: null,
            chatRequest: null,
            requestChat: (request) => {
              if (request.kind !== "open") return;

              setActive(
                topics.find((topic) => topic.id === request.chatId) ?? null,
              );
            },
          }}
        >
          <InboxAttentionContext
            value={{
              entries: [],
              waitingChats: waiting,
              chats: waiting,
              needsCount: waiting.length,
              loading: false,
              error: null,
              reload: () => {},
              statuses: new Map(),
              reminders: new Map(),
              latestStatusChanges: new Map(),
            }}
          >
            <div className="relative h-128 catalog-viewport">
              <div
                ref={view}
                tabIndex={-1}
                role="region"
                aria-label="Inbox"
                className="absolute inset-0"
                hidden={!!active}
              >
                <TestReads>
                  <Inbox
                    active={!active}
                    revision={0}
                    select={() => {}}
                    onBrowse={() => {}}
                  />
                </TestReads>
              </div>
              {active && (
                <Conversation
                  key={active.id}
                  topic={active}
                  example={active.id === topics[0]?.id ? example : "question"}
                  answerMode={answerMode}
                  drafts={drafts}
                  back={() => {
                    returning.current = active.title;
                    setActive(null);
                  }}
                  reply={replies[active.id]}
                  onReply={(text) =>
                    setReplies((prev) => ({ ...prev, [active.id]: text }))
                  }
                />
              )}
            </div>
          </InboxAttentionContext>
        </ChatFeatureContext>
      </ChatClientContext>
      <ClearMocksLast />
    </>
  );
}

type ConversationProps = {
  topic: Topic;
  example: RequestExample;
  answerMode: AnswerMode;
  drafts: QuestionDrafts;
  back: () => void;
  reply: string | undefined;
  onReply: (response: string) => void;
};
function Conversation({
  topic,
  example,
  answerMode,
  drafts,
  back,
  reply,
  onReply,
}: ConversationProps) {
  const answerDrafts = useSyncExternalStore(drafts.subscribe, drafts.snapshot);
  const crumb = useRef<HTMLSpanElement>(null);
  const attempted = useRef(false);
  const focusBack = () => crumb.current?.querySelector("button")?.focus();
  useLayoutEffect(() => {
    if (reply) focusBack();
  }, [reply]);
  const approval = isApprovalExample(example);
  const audience = topic.choices.map((label) => ({ id: label, label }));
  const parts =
    example === "multiple questions"
      ? [
          {
            id: "audience",
            prompt: topic.subject,
            multi_select: false,
            options: audience,
          },
          noteChanges,
        ]
      : example === "choose several"
        ? [noteChanges]
        : undefined;
  const request: PendingRequest = {
    id: topic.id,
    at,
    kind: "request",
    request: approval ? "approval" : "question",
    title: approval ? "Codex requests approval" : "Codex is asking you",
    subject: topic.subject,
    ...(approval && {
      reason: "Run the local release note checks in this project's folder.",
      command: "npm run lint:release-notes",
    }),
    options:
      example === "described approval"
        ? [
            approvalOptions[0]!,
            {
              ...approvalOptions[1]!,
              description:
                "Run this same command again throughout the current session.",
            },
            approvalOptions[2]!,
          ]
        : approval
          ? approvalOptions
          : parts
            ? []
            : audience,
    ...(parts && { parts }),
    free_text: false,
    state: "pending",
  };
  return (
    <section
      aria-label="Chat"
      className="chat-pane flex h-full min-w-0 flex-col"
    >
      <PaneHeader
        title={topic.title}
        leading={
          <span ref={crumb}>
            <ReturnCrumb origin="Inbox" separator={false} onReturn={back} />
          </span>
        }
      />
      <div className="q-scroll min-h-0 flex-1 overflow-auto px-4 py-6">
        <div className="mx-auto grid max-w-160 gap-4">
          <div className="chat-you-part">
            <div className="flex flex-col items-end">
              <div className="chat-you-box">
                <div className="chat-you">
                  <span className="sr-only">You </span>
                  {topic.prompt}
                </div>
              </div>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <HarnessMark name="Codex" harness="codex" decorative />
            <strong>Codex</strong>
            <ChatStatus
              spinner
              status={
                reply
                  ? { rank: "working", unseen: false, word: "Working" }
                  : approval
                    ? { rank: "approval", unseen: false, word: "Approval" }
                    : { rank: "question", unseen: false, word: "Question" }
              }
            />
          </div>
          <p>{topic.response}</p>
          {reply ? (
            <p role="status">You chose {reply}.</p>
          ) : (
            <ActivityDock
              chat={chatState({
                id: topic.id,
                title: topic.title,
                activity: "waiting",
              })}
              requests={[request]}
              questionDrafts={drafts}
              answerDrafts={answerDrafts}
              focusFirst
              focusTarget={{ id: topic.id }}
              onLeave={focusBack}
              onAnswer={async (_, answer) => {
                // Keep the synthetic request waiting so pending controls can be inspected.
                if (answerMode === "pending")
                  return new Promise<void>(() => {});
                if (answerMode === "fail once" && !attempted.current) {
                  attempted.current = true;
                  throw new Error("The example lost its connection.");
                }
                onReply(
                  "option_id" in answer
                    ? (request.options.find(({ id }) => id === answer.option_id)
                        ?.label ?? answer.option_id)
                    : "text" in answer
                      ? answer.text
                      : answer.answers
                          .flatMap((part) => part.values)
                          .join(", "),
                );
              }}
            />
          )}
        </div>
      </div>
    </section>
  );
}
