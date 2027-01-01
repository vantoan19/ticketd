import { ChatError } from "@/features/chats/client";
import type { ChatState, TranscriptItem } from "@/features/chats/client";
import {
  type BeginHandover,
  type ContinueHandover,
  handoverCheckSchema,
  handoverChoicesSchema,
  handoverContinuedSchema,
  handoverReviewSchema,
  handoverSetAsideSchema,
} from "@/features/chats/handover/commands";
import type { HeldMessage, SendHeld } from "@/features/chats/handover/held";
import type { HandoverParty } from "@/features/chats/handover/party";
import type { HandoverState } from "@/features/chats/handover/state";

/** What the mock Chat host lets a handoff read and change. */
export interface HandoverHost {
  chat(chatId: string): ChatState;
  turnRuns(chat: ChatState): boolean;
  set(chatId: string, handover: HandoverState | undefined): void;
  hold(chatId: string, held: HeldMessage[] | undefined): void;
  send(chatId: string, text: string): void;
  push(chatId: string, item: TranscriptItem): void;
  now: string;
}

// Invented, like everything in the mock.
const REVIEWER = { id: "mock-reviewer", name: "Reviewer" };
const ELSEWHERE = { id: "mock-elsewhere", name: "Elsewhere" };
const PERMISSION = { id: "default", label: "Ask first" };

/**
 * One handoff per Chat, taken through its phases: a running Turn makes it wait until
 * it is checked, then it is reviewed, continued, and accepted by the next check.
 */
export function mockHandovers(host: HandoverHost) {
  const open = new Map<
    string,
    { requestId: string; chatId: string; draft: string }
  >();
  const sides = (chat: ChatState) => {
    const harness = { id: chat.harness.id, name: chat.harness.name };
    const from: HandoverParty = { harness };
    const reviewer: HandoverParty = {
      agent: REVIEWER,
      harness,
      permission: PERMISSION,
    };
    return { from, reviewer };
  };
  const found = (handoverId: string) => {
    const saved = open.get(handoverId);
    const state = saved && host.chat(saved.chatId).handover;
    if (!saved || state?.id !== handoverId)
      throw new ChatError("stale", "That handoff is no longer open.");
    return { saved, state };
  };
  const review = (handoverId: string) => {
    const { saved, state } = found(handoverId);
    const sections = [
      {
        id: "guide",
        version: "1",
        kind: "task_context" as const,
        title: "How this works",
        body: "You take over the work in this Chat.",
        removable: false,
      },
      {
        id: "excerpts",
        version: "1",
        kind: "task_context" as const,
        title: "From the conversation",
        body: "Make the sync retry safe.",
        removable: true,
      },
    ];
    return handoverReviewSchema.parse({
      handover_id: handoverId,
      chat_id: saved.chatId,
      to: state.to,
      destination: {
        agent_id: REVIEWER.id,
        agent_name: REVIEWER.name,
        participant: null,
        harness: state.to.harness.id,
        account_id: null,
        model: null,
        effort: null,
        permission: PERMISSION.id,
      },
      returning: false,
      folder: "/work/app",
      sections,
      over: 0,
      parts: [
        { id: "destination", version: "1" },
        ...sections.map(({ id, version }) => ({ id, version })),
      ],
      version: "1",
      draft: saved.draft,
    });
  };
  const outstanding = (handoverId: string) => {
    const { state } = found(handoverId);
    return state.outstanding;
  };
  return {
    async handoverChoices(chatId: string) {
      const chat = host.chat(chatId);
      const { from, reviewer } = sides(chat);
      return handoverChoicesSchema.parse({
        from,
        agents: [
          {
            to: { agent: ELSEWHERE, harness: { id: "other", name: "Other" } },
            blocker: {
              code: "other_harness",
              sentence: "This Agent runs with another Harness.",
            },
          },
          { to: reviewer },
        ],
        harnesses: [],
        queued: chat.queue.length,
      });
    },
    async beginHandover(input: BeginHandover) {
      const chat = host.chat(input.chat_id);
      if (chat.handover) {
        if (open.get(chat.handover.id)?.requestId === input.request_id)
          return chat.handover.id;
        throw new ChatError(
          "failed",
          "This Chat already has a handoff. Finish or cancel it first.",
        );
      }
      if (input.to.agent_id !== REVIEWER.id)
        throw new ChatError("failed", "This one cannot take over the Chat.");
      const running = host.turnRuns(chat);
      const { from, reviewer } = sides(chat);
      const id = `handover-${input.request_id}`;
      open.set(id, {
        requestId: input.request_id,
        chatId: chat.id,
        draft: "",
      });
      host.set(chat.id, {
        id,
        phase: running ? "waiting" : "review",
        timing: input.timing,
        from,
        to: reviewer,
        running,
        outstanding: running
          ? [
              {
                id: "turn",
                kind: "turn",
                title: "The current turn",
                stoppable: true,
                stopping: input.timing === "stop",
              },
            ]
          : [],
        since: host.now,
      });
      return id;
    },
    /** Each check moves a waiting or a starting handoff one step on. */
    async checkHandover(chatId: string) {
      const state = host.chat(chatId).handover;
      if (state?.phase === "waiting")
        host.set(chatId, {
          ...state,
          phase: "review",
          running: false,
          outstanding: [],
        });
      if (state?.phase === "starting") {
        host.push(chatId, {
          id: `handover:${state.id}`,
          at: host.now,
          kind: "handover",
          handover_id: state.id,
          from: state.from,
          to: state.to,
          parts: 2,
        });
        host.push(chatId, {
          id: `${state.id}-message`,
          at: host.now,
          kind: "user",
          text: state.instruction ?? "",
          delivery: "delivered",
        });
        open.delete(state.id);
        host.set(chatId, undefined);
        // Written for the earlier Agent before the handoff, so it waits.
        host.hold(chatId, [
          {
            id: `${state.id}-held`,
            text: "Publish the branch.",
            editing: false,
            to: { harness: state.from.harness },
            kind: "message",
          },
        ]);
      }
      return handoverCheckSchema.parse({
        outstanding: state && open.has(state.id) ? outstanding(state.id) : [],
      });
    },
    async cancelHandover(handoverId: string) {
      const { saved } = found(handoverId);
      open.delete(handoverId);
      host.set(saved.chatId, undefined);
    },
    /** Only a handoff nobody can confirm: the message stays, with that said of it. */
    async setAsideHandover(handoverId: string) {
      const { saved, state } = found(handoverId);
      if (state.phase !== "unknown")
        throw new ChatError("failed", "There is nothing to set aside.");
      host.push(saved.chatId, {
        id: `${handoverId}-message`,
        at: host.now,
        kind: "user",
        text: state.instruction ?? "",
        delivery: "set_aside",
        handoff: { to: state.to, set_aside: true },
      });
      open.delete(handoverId);
      host.set(saved.chatId, undefined);
      return handoverSetAsideSchema.parse({ outcome: "set_aside" });
    },
    async sendHeld(input: SendHeld) {
      const held = host.chat(input.chat_id).held ?? [];
      const message = held.find((item) => item.id === input.message_id);
      if (!message)
        throw new ChatError("stale", "This message is no longer waiting.");
      const rest = held.filter((item) => item !== message);
      host.hold(input.chat_id, rest.length ? rest : undefined);
      host.send(input.chat_id, message.text);
    },
    handoverReview: async (handoverId: string) => review(handoverId),
    async saveHandoverDraft(handoverId: string, text: string) {
      found(handoverId).saved.draft = text;
    },
    async continueHandover(input: ContinueHandover) {
      const { saved, state } = found(input.handover_id);
      if (state.phase !== "review")
        throw new ChatError("stale", "This handoff isn’t ready to continue.");
      const changed = review(input.handover_id)
        .parts.filter(
          (part) =>
            !input.seen.some(
              (seen) => seen.id === part.id && seen.version === part.version,
            ),
        )
        .map((part) => part.id);
      if (changed.length)
        return handoverContinuedSchema.parse({ outcome: "changed", changed });
      saved.draft = input.text;
      host.set(saved.chatId, {
        ...state,
        phase: "starting",
        instruction: input.text,
      });
      return handoverContinuedSchema.parse({ outcome: "sent" });
    },
  };
}
