/** The next message says who goes on: one line before it is sent, one row after. */
import { useId, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import type { HandoverParty } from "@/features/chats/handover/party";
import type { HandoverState } from "@/features/chats/handover/state";
import {
  nameOf,
  nextName,
  sameAgent,
  stopsWords,
  type Waiting,
} from "@/features/chats/handover/takes-over";
import "./handover.css";

/** In the message box, before anything is sent. */
export function TakesOverLine({
  from,
  to,
  sentence,
  notes,
  stuck,
  fix,
  gets,
  onCancel,
}: {
  from: HandoverParty;
  to: HandoverParty;
  sentence: string;
  notes: readonly string[];
  /** Send is off, and the line says why. */
  stuck: boolean;
  /** The button that mends it. */
  fix?: ReactNode;
  gets: ReactNode;
  onCancel: () => void;
}) {
  return (
    <div className="takes-over" data-stuck={stuck ? "" : undefined}>
      <DesktopIcon
        name={stuck ? "TriangleAlert" : "ArrowRightLeft"}
        size={14}
      />
      <span role="status">
        {sentence}
        {notes.map((note) => (
          <small key={note}>{note}</small>
        ))}
      </span>
      {fix}
      {gets}
      <IconButton
        type="button"
        variant="ghost"
        size="icon-compact"
        label={`Stay with ${sameAgent(from, to) ? from.harness.name : nameOf(from)}`}
        onClick={onCancel}
      >
        <DesktopIcon name="X" />
      </IconButton>
    </div>
  );
}

export interface WaitingMessage {
  id: string;
  text: string;
  files: readonly { name: string }[];
}

function Files({ files }: { files: readonly { name: string }[] }) {
  if (!files.length) return null;
  const names = files.map((file) => file.name).join(", ");
  return (
    <Tooltip content={names}>
      <span
        className="chat-queue-files"
        role="img"
        aria-label={files.length === 1 ? "1 file" : `${files.length} files`}
      >
        <DesktopIcon name="Paperclip" size={14} />
        <span aria-hidden>{files.length}</span>
      </span>
    </Tooltip>
  );
}

function Row({
  text,
  files,
  children,
}: {
  text: string;
  files: readonly { name: string }[];
  children?: ReactNode;
}) {
  return (
    <li className="chat-queue-card">
      <div className="flex min-h-8 w-full items-center">
        <span className="chat-queue-main">
          <span className="chat-queue-text">
            {text || files.map((file) => file.name).join(", ")}
          </span>
        </span>
        <Files files={files} />
        {children && <span className="chat-queue-actions">{children}</span>}
      </div>
    </li>
  );
}

/** Sent, and waiting like every other queued message. One sentence says for what. */
export function TakesOverQueue({
  state,
  words,
  fix,
  behind,
  onAct,
  onEdit,
  onCancel,
  onSetAside,
  onEditBehind,
  onRemoveBehind,
}: {
  state: HandoverState;
  words: Waiting;
  /** The button that mends what it waits for, where that is more than a press. */
  fix?: ReactNode;
  behind: readonly WaitingMessage[];
  onAct: (act: NonNullable<Waiting["act"]>) => void;
  onEdit: () => void;
  onCancel: () => void;
  onSetAside: () => void;
  onEditBehind: (id: string) => void;
  onRemoveBehind: (id: string) => void;
}) {
  const { from, to, phase, outstanding } = state;
  const { act, label, stuck, calm, busy } = words;
  const warns = stuck && !calm;
  const press = act && (
    <Button
      type="button"
      variant={stuck ? "secondary" : "ghost"}
      size="compact"
      disabled={
        act === "stop_work" &&
        outstanding.every((one) => one.stopping || !one.stoppable)
      }
      onClick={() => onAct(act)}
    >
      {label}
    </Button>
  );
  const names = outstanding
    .filter((one) => one.kind !== "turn")
    .map((one) => one.title)
    .join(", ");
  const tooltip =
    act === "now"
      ? stopsWords(state)
      : act === "stop_work"
        ? from.harness.id === "antigravity" && outstanding.length > 1
          ? `${from.harness.name} can only stop everything at once: ${names}`
          : names
        : undefined;
  return (
    <section
      className="chat-queue takes-over-queue"
      data-stuck={stuck ? "" : undefined}
      data-warns={warns ? "" : undefined}
      aria-label={
        sameAgent(from, to)
          ? `Switch to ${to.harness.name}`
          : `Handoff to ${nextName(from, to)}`
      }
    >
      <div className="chat-queue-head">
        {busy ? (
          <Spinner size={14} aria-hidden />
        ) : (
          <DesktopIcon
            name={warns ? "TriangleAlert" : "ArrowRightLeft"}
            size={14}
          />
        )}
        <span role="status">{words.sentence}</span>
        <span className="takes-over-act">
          {fix ??
            (tooltip && press ? (
              <Tooltip content={tooltip}>{press}</Tooltip>
            ) : (
              press
            ))}
        </span>
      </div>
      <ol>
        <Row text={state.message} files={state.files}>
          {phase === "unknown" ? (
            <IconButton
              type="button"
              label="Stop waiting. It may have arrived"
              size="icon-compact"
              onClick={onSetAside}
            >
              <DesktopIcon name="X" />
            </IconButton>
          ) : (
            (phase === "waiting" || phase === "review") && (
              <>
                <IconButton
                  type="button"
                  label="Edit in the message box"
                  size="icon-compact"
                  onClick={onEdit}
                >
                  <DesktopIcon name="Pencil" />
                </IconButton>
                <IconButton
                  type="button"
                  label={`Remove. ${sameAgent(from, to) ? from.harness.name : nameOf(from)} stays`}
                  size="icon-compact"
                  onClick={onCancel}
                >
                  <DesktopIcon name="X" />
                </IconButton>
              </>
            )
          )}
        </Row>
        {behind.map((message) => (
          <Row key={message.id} text={message.text} files={message.files}>
            <IconButton
              type="button"
              label={`Edit “${message.text}”`}
              size="icon-compact"
              onClick={() => onEditBehind(message.id)}
            >
              <DesktopIcon name="Pencil" />
            </IconButton>
            <IconButton
              type="button"
              label={`Remove “${message.text}”`}
              size="icon-compact"
              onClick={() => onRemoveBehind(message.id)}
            >
              <DesktopIcon name="X" />
            </IconButton>
          </Row>
        ))}
      </ol>
    </section>
  );
}

/** The message and its files remain visible together until it leaves the queue. */
export function HeldMessageText({
  text,
  files,
  children,
}: {
  text: string;
  files: readonly { name: string }[];
  children?: ReactNode;
}) {
  const names = files.map((file) => file.name).join(", ");
  return (
    <span className="chat-queue-text">
      {text || names}
      {text && names && <small>{names}</small>}
      {children}
    </span>
  );
}

/** Written for the outgoing side before the handoff: they wait for a decision. */
export function OnHold({
  name,
  messages,
}: {
  name: string;
  messages: readonly WaitingMessage[];
}) {
  const [open, setOpen] = useState(false);
  const list = useId();
  if (!messages.length) return null;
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
          {messages.map((message) => (
            <li key={message.id} className="handover-held-row">
              <HeldMessageText text={message.text} files={message.files} />
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
