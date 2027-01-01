import { ChatError } from "@/features/chats/client";
import type {
  ChatState,
  LinkedRecord,
  LinkRef,
  TranscriptItem,
} from "@/features/chats/client";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import {
  handoverCheckSchema,
  handoverChoicesSchema,
  handoverSetAsideSchema,
  type HandoverSent,
  type HandoverTo,
  type PreviewHandover,
  type SendHandover,
  takenBackSchema,
} from "@/features/chats/handover/commands";
import type { HeldMessage, SendHeld } from "@/features/chats/handover/held";
import { mockPreview, mockSent } from "@/features/chats/handover/mock-preview";
import type { HandoverParty } from "@/features/chats/handover/party";
import type { WaitingReply } from "@/features/chats/handover/replies";
import type {
  HandoverState,
  HandoverWait,
} from "@/features/chats/handover/state";

/** What the mock Chat host lets a handoff read and change. */
export interface HandoverHost {
  chat(chatId: string): ChatState;
  turnRuns(chat: ChatState): boolean;
  set(
    chatId: string,
    handover: HandoverState | undefined,
    links?: LinkedRecord[],
  ): void;
  links(chatId: string, links: LinkRef[]): LinkedRecord[];
  restartAt(chatId: string, at: string | undefined): void;
  hold(chatId: string, held: HeldMessage[] | undefined): void;
  send(chatId: string, text: string): void;
  /** Takes these messages out of the Queue. */
  unqueue(chatId: string, ids: readonly string[]): void;
  pauseQueue(chatId: string): void;
  /** Ends the running Turn, as the person's Stop does. */
  halt(chatId: string): void;
  /** The Chat is the destination's from now on. */
  accepted(chatId: string, to: HandoverParty): void;
  replies(chatId: string, replies: WaitingReply[] | undefined): void;
  push(chatId: string, item: TranscriptItem): void;
  now: string;
}

// Invented, like everything in the mock.
const PROGRAMS = [
  { id: "claude-code", name: "Claude Code", ask: "Ask before edits" },
  { id: "codex", name: "Codex", ask: "Codex settings" },
  { id: "antigravity", name: "Antigravity", ask: "Ask for approval" },
];
const program = (id: string) => {
  const found = PROGRAMS.find((one) => one.id === id)!;
  return {
    harness: { id: found.id, name: found.name },
    permission: {
      id: found.id === "codex" ? "own" : "default",
      label: found.ask,
    },
  };
};
const permissions = (id: string) => [
  {
    ...program(id).permission,
    description: null,
    semantics: "ask",
    availability: "native",
    is_default: true,
  },
];
const signedOut = (name: string) => ({
  kind: "not_signed_in" as const,
  title: `${name} is not signed in`,
  blocks_send: true,
});

/** The host's answer to whatever would start a Turn in a held Chat. */
export const heldError = () =>
  new ChatError(
    "failed",
    "A handoff is waiting in this Chat. Finish or cancel it first.",
  );

/**
 * One handoff per Chat. Sent while a Turn runs it waits, and goes when the Turn ends;
 * each check then takes it one step on.
 */
export function mockHandovers(host: HandoverHost) {
  interface Saved {
    input: SendHandover;
    chatId: string;
    /** The restart the hold keeps. */
    restartAt?: string | undefined;
    /** The messages that were queued before it, which stay held. */
    before: string[];
  }
  const open = new Map<string, Saved>();
  /** Each request that made a handoff, answered again when repeated. */
  const claimed = new Map<string, { id: string; input: string }>();
  const sentWith = new Map<string, HandoverSent>();
  const stateOf = (chatId: string) => host.chat(chatId).handover;
  const change = (chatId: string, changes: Partial<HandoverState>) => {
    const state = stateOf(chatId);
    if (state) host.set(chatId, { ...state, ...changes });
  };
  const found = (handoverId: string) => {
    const saved = open.get(handoverId);
    const state = saved && stateOf(saved.chatId);
    if (!saved || state?.id !== handoverId)
      throw new ChatError("stale", "That handoff is no longer open.");
    return { saved, state };
  };
  const from = (chat: ChatState): HandoverParty => ({
    ...program(chat.harness.id),
    harness: { id: chat.harness.id, name: chat.harness.name },
    agent: { id: "mock-builder", name: "Builder" },
  });
  /** Who can take over this Chat: Agents first, then the other programs. */
  const choices = (chatId: string) => {
    const chat = host.chat(chatId);
    const own = chat.harness.id;
    const other = own === "codex" ? "claude-code" : "codex";
    return handoverChoicesSchema.parse({
      from: from(chat),
      agents: [
        {
          to: {
            agent: { id: "mock-reviewer", name: "Reviewer" },
            ...program(own),
          },
          notes: [],
        },
        {
          to: {
            agent: { id: "mock-security", name: "Security Expert" },
            ...program(other),
          },
          notes: [],
        },
        {
          to: {
            agent: { id: "mock-writer", name: "Writer" },
            ...program("antigravity"),
          },
          needs: signedOut("Antigravity"),
          notes: [],
        },
        {
          to: {
            agent: { id: "mock-elsewhere", name: "Elsewhere" },
            harness: { id: "other", name: "Other" },
          },
          blocker: {
            code: "other_harness",
            sentence: "This Agent runs with another Harness.",
          },
          notes: [],
        },
      ],
      harnesses: PROGRAMS.filter((one) => one.id !== own).map((one) => ({
        to: {
          ...program(one.id),
          agent: { id: "mock-builder", name: "Builder" },
        },
        ...(one.id === "antigravity" && { needs: signedOut(one.name) }),
        notes: [],
        permissions: permissions(one.id),
      })),
      queued: chat.queue.length,
      running: host.turnRuns(chat),
      timings: host.turnRuns(chat) ? ["after_turn", "stop"] : ["now"],
      restart_at: chat.continue_at ?? undefined,
    });
  };
  const partyOf = (chat: ChatState, to: HandoverTo) => {
    const all = choices(chat.id);
    const choice = !to.harness
      ? all.agents.find((one) => one.to.agent?.id === to.agent_id)
      : all.harnesses.find((one) => one.to.harness.id === to.harness);
    if (!choice || ("blocker" in choice && choice.blocker))
      throw new ChatError("failed", "This one cannot take over the Chat.");
    return choice;
  };
  const preview = (input: PreviewHandover) => {
    const chat = {
      ...host.chat(input.chat_id),
      links: host.links(input.chat_id, input.links),
    };
    const choice = partyOf(chat, input.to);
    return {
      ...mockPreview(chat, choice.to, input.edits),
      ...(choice.needs && { needs: choice.needs }),
    };
  };
  const remove = (handoverId: string) => {
    const { saved } = found(handoverId);
    open.delete(handoverId);
    host.set(saved.chatId, undefined);
    // Cancelling never starts work: a time that has passed stays gone.
    if (saved.restartAt && Date.parse(saved.restartAt) > Date.now())
      host.restartAt(saved.chatId, saved.restartAt);
  };
  const accept = (chatId: string) => {
    const state = stateOf(chatId)!;
    const saved = open.get(state.id)!;
    const held = host
      .chat(chatId)
      .queue.filter((item) => saved.before.includes(item.id));
    host.push(chatId, {
      id: `handover:${state.id}`,
      at: host.now,
      kind: "handover",
      handover_id: state.id,
      from: state.from,
      to: state.to,
      parts: sentWith.get(state.id)?.sections.length ?? 0,
    });
    host.push(chatId, {
      id: `${state.id}-message`,
      at: host.now,
      kind: "user",
      text: state.message,
      ...(state.files.length && { attachments: state.files }),
      delivery: "delivered",
    });
    open.delete(state.id);
    host.set(chatId, undefined);
    host.accepted(chatId, state.to);
    // Written for the earlier side before the handoff, so it waits.
    if (held.length) {
      host.unqueue(chatId, saved.before);
      host.hold(
        chatId,
        held.map((item) => ({
          id: item.id,
          text: item.text,
          ...(item.attachments && { attachments: item.attachments }),
          editing: false,
          to: state.from,
          kind: "message",
        })),
      );
    }
  };
  /** The person's own Stop keeps the next one waiting; the host's does not. */
  const turnEnded = (chatId: string, stopped = false) => {
    const state = stateOf(chatId);
    if (state?.phase !== "waiting") return;
    const waits = stopped && state.timing === "after_turn";
    change(chatId, {
      phase: waits ? "review" : "starting",
      running: false,
      outstanding: [],
      would_stop: undefined,
      ...(waits && { ended: "stopped", waits: { why: "stopped" } }),
    });
  };

  return {
    turnEnded,
    /** A message written after the handoff's own waits behind it. */
    queuedBehind(chatId: string, messageId: string) {
      const state = stateOf(chatId);
      if (state) change(chatId, { behind: [...state.behind, messageId] });
    },
    /** Sets what a waiting message waits for, as the host would. */
    holdHandover(chatId: string, why: HandoverWait, sentence?: string) {
      change(chatId, { phase: "review", waits: { why, sentence } });
    },
    handoverChoices: async (chatId: string) => choices(chatId),
    previewHandover: async (input: PreviewHandover) => preview(input),
    async sendHandover(input: SendHandover) {
      const repeated = claimed.get(input.request_id);
      const request = JSON.stringify(input);
      if (repeated) {
        if (repeated.input !== request)
          throw new ChatError(
            "failed",
            "This handoff request was already used.",
          );
        return repeated.id;
      }
      const chat = host.chat(input.chat_id);
      if (chat.handover) throw heldError();
      const restartAt = chat.continue_at ?? undefined;
      if (restartAt && input.cancel_restart !== restartAt)
        throw new ChatError(
          "restart_scheduled",
          "A restart is scheduled for this Chat. Confirm that it is cancelled first.",
          undefined,
          restartAt,
        );
      const what = preview({
        chat_id: chat.id,
        to: input.to,
        edits: input.edits,
        text: input.text,
        links: input.links,
      });
      if (what.blocker) throw new ChatError("failed", what.blocker.sentence);
      if (what.over)
        throw new ChatError("failed", "What goes along is too long.");
      const text = input.text.trimStart();
      if (text.startsWith("/") || text.startsWith("!"))
        throw new ChatError(
          "failed",
          "A handoff cannot start with a command. Write what should happen next.",
        );
      const running = host.turnRuns(chat);
      const id = `handover-${input.request_id}`;
      claimed.set(input.request_id, { id, input: request });
      sentWith.set(id, {
        sections: mockSent(what, input.left_out),
        access: what.access,
      });
      open.set(id, {
        input,
        chatId: chat.id,
        restartAt,
        before: chat.queue.map((item) => item.id),
      });
      host.restartAt(chat.id, undefined);
      host.pauseQueue(chat.id);
      const handover: HandoverState = {
        id,
        phase: running ? "waiting" : "starting",
        timing: input.timing,
        from: from(chat),
        to: what.to,
        running,
        outstanding: running
          ? [
              {
                id: "turn",
                kind: "turn",
                title: "The current turn",
                stoppable: true,
                stopping: false,
              },
            ]
          : [],
        message: input.text,
        files: input.attachments.map((file, index) => ({
          id: `${id}-file-${index}`,
          name: file.name,
          media_type: "text/plain",
        })),
        behind: [],
        ...(running && {
          would_stop: {
            turn: true,
            sub_agents: 0,
            background_tasks: 0,
            advice: 0,
            stay_running: 0,
          },
        }),
        restart_at: restartAt,
        since: host.now,
      };
      host.set(chat.id, handover, host.links(chat.id, input.links));
      return id;
    },
    async takeOverNow(handoverId: string) {
      const { saved } = found(handoverId);
      change(saved.chatId, { timing: "stop", waits: undefined });
      if (host.turnRuns(host.chat(saved.chatId))) host.halt(saved.chatId);
      turnEnded(saved.chatId);
    },
    async startHandover(handoverId: string) {
      const { saved, state } = found(handoverId);
      if (state.waits?.why === "gone")
        throw new ChatError("failed", state.waits.sentence ?? "It is gone.");
      change(saved.chatId, {
        waits: undefined,
        phase: host.turnRuns(host.chat(saved.chatId)) ? "waiting" : "starting",
      });
    },
    async takeBackHandover(handoverId: string) {
      const { saved, state } = found(handoverId);
      if (state.phase === "sending" || state.phase === "unknown")
        throw new ChatError(
          "failed",
          "The message may already have been sent.",
        );
      const { input } = saved;
      remove(handoverId);
      return takenBackSchema.parse({
        to: input.to,
        text: input.text,
        attachments: input.attachments satisfies ChatAttachmentInput[],
        left_out: input.left_out,
        edits: input.edits,
      });
    },
    async cancelHandover(handoverId: string) {
      const { state } = found(handoverId);
      if (state.phase === "sending" || state.phase === "unknown")
        throw new ChatError(
          "failed",
          "The message may already have been sent and cannot be cancelled.",
        );
      remove(handoverId);
    },
    /** Each check moves a handoff one step on. */
    async checkHandover(chatId: string) {
      const state = stateOf(chatId);
      if (state && !state.waits) {
        if (state.phase === "waiting") {
          if (!host.turnRuns(host.chat(chatId))) turnEnded(chatId);
        } else if (open.has(state.id)) accept(chatId);
      }
      return handoverCheckSchema.parse({
        outstanding: stateOf(chatId)?.outstanding ?? [],
      });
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
        text: state.message,
        delivery: "set_aside",
        handoff: { to: state.to, set_aside: true },
      });
      open.delete(handoverId);
      host.set(saved.chatId, undefined);
      return handoverSetAsideSchema.parse({ outcome: "set_aside" });
    },
    async stopHandoverWork(chatId: string, workId: string) {
      const state = stateOf(chatId);
      if (!state)
        throw new ChatError("stale", "That handoff is no longer open.");
      const left = state.outstanding.filter((work) =>
        workId === "all"
          ? work.kind !== "turn" &&
            work.kind !== "sub_agent" &&
            work.kind !== "background_task"
          : work.id !== workId,
      );
      change(chatId, { outstanding: left });
      if (!left.length) {
        if (state.running) host.halt(chatId);
        turnEnded(chatId);
      }
      return handoverCheckSchema.parse({ outstanding: left });
    },
    async handoverSent(handoverId: string) {
      const sent = sentWith.get(handoverId);
      if (!sent) throw new ChatError("failed", "That handoff was not found.");
      return sent;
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
    async readWaitingReply(chatId: string, adviceId: string) {
      const replies = host.chat(chatId).waiting_replies ?? [];
      if (!replies.some((reply) => reply.advice_id === adviceId))
        throw new ChatError("failed", "That reply is not waiting.");
      const rest = replies.filter((reply) => reply.advice_id !== adviceId);
      host.replies(chatId, rest.length ? rest : undefined);
      return "A retry can charge twice without an idempotency key.";
    },
  };
}
