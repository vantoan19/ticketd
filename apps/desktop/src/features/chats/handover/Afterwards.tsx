/** What a handoff leaves behind: messages on hold, a reply only you may read, a mark. */
import { useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  useChatClient,
  type ChatClient,
  type ChatState,
} from "@/features/chats/client";
import {
  heldMessageGroups,
  type HeldMessage,
} from "@/features/chats/handover/held";
import type { HandoverParty } from "@/features/chats/handover/party";
import { nameOf } from "@/features/chats/handover/takes-over";
import { HeldMessageText } from "@/features/chats/handover/TakesOver";
import { formatTime } from "@/lib/format";
import "./handover.css";

type Run = (action: Promise<unknown>, name: string) => void;

/** Who is responsible for the Chat now: whom a held message would go to. */
const responsible = (chat: ChatState) => chat.agent_name ?? chat.harness.name;

/** Messages written for an earlier side. Each one goes only when it is sent by hand. */
export function HeldMessages({
  chat,
  run,
  onEdit,
  onRemove,
  onLeft,
}: {
  chat: ChatState;
  /** Runs a command and says a refusal once. */
  run: Run;
  /** The pressed button is about to leave with its row: the keyboard needs a place. */
  onLeft: () => void;
  onEdit: (messageId: string) => void;
  onRemove: (messageId: string) => void;
}) {
  return heldMessageGroups(chat.held ?? []).map(({ id, to, messages }) => (
    <Held
      key={id}
      name={nameOf(to)}
      chat={chat}
      messages={messages}
      run={run}
      onEdit={onEdit}
      onRemove={onRemove}
      onLeft={onLeft}
    />
  ));
}

function Held({
  name,
  chat,
  messages,
  run,
  onEdit,
  onRemove,
  onLeft,
}: {
  name: string;
  chat: ChatState;
  messages: readonly HeldMessage[];
  run: Run;
  onEdit: (messageId: string) => void;
  onRemove: (messageId: string) => void;
  onLeft: () => void;
}) {
  const client = useChatClient();
  const [open, setOpen] = useState(false);
  // One click sends once, however long the answer takes.
  const [sending, setSending] = useState<ReadonlySet<string>>(new Set());
  const list = useId();
  const next = responsible(chat);
  const send = (messageId: string) => {
    if (!client.sendHeld) return;
    onLeft();
    setSending((all) => new Set(all).add(messageId));
    run(
      client
        .sendHeld({
          chat_id: chat.id,
          message_id: messageId,
          command_id: crypto.randomUUID(),
        })
        .finally(() =>
          setSending((all) => {
            const rest = new Set(all);
            rest.delete(messageId);
            return rest;
          }),
        ),
      "send the message",
    );
  };
  return (
    <section
      className="chat-queue handover-held"
      aria-label={`Held for ${name}`}
    >
      <button
        type="button"
        className="handover-held-head"
        aria-expanded={open}
        aria-controls={open ? list : undefined}
        onClick={() => setOpen(!open)}
      >
        <DesktopIcon name="Pause" size={14} />
        <span>
          {messages.length === 1
            ? `1 message for ${name} is on hold`
            : `${messages.length} messages for ${name} are on hold`}
        </span>
        <DesktopIcon name="ChevronDown" size={14} />
      </button>
      {open && (
        <ol id={list}>
          {messages.map((message) => {
            const words =
              message.text ||
              (message.attachments ?? []).map((file) => file.name).join(", ");
            return (
              <li key={message.id} className="handover-held-row">
                <HeldMessageText
                  text={message.text}
                  files={message.attachments ?? []}
                >
                  {message.cannot_send && <small>{message.cannot_send}</small>}
                </HeldMessageText>
                <Button
                  type="button"
                  variant="ghost"
                  size="quiet"
                  aria-label={`Send “${words}” to ${next}`}
                  disabled={
                    message.editing ||
                    message.from_design ||
                    Boolean(message.cannot_send) ||
                    sending.has(message.id)
                  }
                  onClick={() => send(message.id)}
                >
                  Send to {next}
                </Button>
                {!message.from_design && (
                  <IconButton
                    type="button"
                    variant="ghost"
                    size="icon-compact"
                    label={`Edit “${words}”`}
                    onClick={() => onEdit(message.id)}
                  >
                    <DesktopIcon name="Pencil" />
                  </IconButton>
                )}
                <IconButton
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  label={`Remove “${words}”`}
                  onClick={() => {
                    onLeft();
                    onRemove(message.id);
                  }}
                >
                  <DesktopIcon name="Trash2" />
                </IconButton>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

interface ReadReply {
  adviceId: string;
  from: string;
  text: string;
}

// The host gives a reply once: what was read stays until it is closed.
const opened = new WeakMap<ChatClient, Map<string, ReadReply[]>>();

/** A reply arrived while the handoff waits. Its recipient is still undecided. */
export function HeldReplyStatus({ chat }: { chat: ChatState }) {
  const waiting = chat.handover?.replies?.some(
    (reply) => reply.standing.kind === "held",
  );
  // Keep the status mounted so a screen reader can announce an incoming reply.
  return (
    <div
      role="status"
      className={
        waiting ? "chat-line chat-continue-line handover-line" : "sr-only"
      }
      data-continue-scheduled={waiting ? "" : undefined}
    >
      {waiting && (
        <>
          <DesktopIcon name="Lock" size={14} />
          <span>A private reply is waiting.</span>
        </>
      )}
    </div>
  );
}

/** Answers the next Agent may not have. Only the person can read them. */
export function PrivateReplies({
  chat,
  run,
  onLeft,
}: {
  chat: ChatState;
  run: Run;
  onLeft: () => void;
}) {
  const client = useChatClient();
  const chats = opened.get(client) ?? new Map<string, ReadReply[]>();
  opened.set(client, chats);
  const [, redraw] = useState(0);
  const read = chats.get(chat.id) ?? [];
  const keep = (replies: ReadReply[]) => {
    chats.set(chat.id, replies);
    redraw((count) => count + 1);
  };
  const waiting = (chat.waiting_replies ?? []).filter(
    (reply) =>
      reply.standing.kind === "withheld" &&
      !read.some((one) => one.adviceId === reply.advice_id),
  );
  // Only what was asked for takes the focus, not what is drawn again.
  const asked = useRef<string | null>(null);
  const open = (adviceId: string, from: string) => {
    if (!client.readWaitingReply) return;
    asked.current = adviceId;
    run(
      client
        .readWaitingReply(chat.id, adviceId)
        .then((text) =>
          keep([...(chats.get(chat.id) ?? []), { adviceId, from, text }]),
        ),
      "read the reply",
    );
  };
  return (
    <>
      {waiting.map((reply) => (
        <div
          key={reply.advice_id}
          className="chat-line chat-continue-line handover-line"
          role="status"
          data-continue-scheduled=""
        >
          <DesktopIcon name="Lock" size={14} />
          <span>
            <strong className="chat-continue-lead">
              A private reply from {reply.adviser_name} is waiting.
            </strong>{" "}
            {responsible(chat)} may not read it.
          </span>
          <span className="chat-spacer" />
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => open(reply.advice_id, reply.adviser_name)}
          >
            Read it
          </Button>
        </div>
      ))}
      {read.map((reply) => (
        <section
          key={reply.adviceId}
          className="chat-line handover-line handover-reply"
          aria-label={`Private reply from ${reply.from}`}
        >
          <div>
            <DesktopIcon name="Lock" size={14} />
            <strong>Private reply from {reply.from}</strong>
            <IconButton
              type="button"
              variant="ghost"
              size="icon-compact"
              label="Close the reply"
              onClick={() => {
                onLeft();
                keep(read.filter((one) => one.adviceId !== reply.adviceId));
              }}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </div>
          <p
            tabIndex={0}
            ref={(words) => {
              if (!words || asked.current !== reply.adviceId) return;
              asked.current = null;
              words.focus();
            }}
          >
            {reply.text}
          </p>
        </section>
      ))}
    </>
  );
}

/** Where a handoff was given up on before anyone knew whether it arrived. */
export function SetAsideDivider({ to, at }: { to: HandoverParty; at: string }) {
  const id = useId();
  return (
    <div
      className="chat-divider handover-divider w-full"
      role="separator"
      aria-labelledby={`${id}-warning ${id}-time`}
    >
      <span>
        <span id={`${id}-warning`}>
          Handoff to <strong>{nameOf(to)}</strong> set aside. It may have
          arrived
        </span>
        <span id={`${id}-time`}>{formatTime(new Date(at))}</span>
      </span>
    </div>
  );
}
