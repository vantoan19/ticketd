import { useId, useState } from "react";
import { ChevronDown, Info, Unplug } from "@/features/chats/icons";
import type { ChatState, MessageNote } from "@/features/chats/client";

const agents = (n: number) => `${n} ${n === 1 ? "sub-agent" : "sub-agents"}`;
const tasks = (n: number) => `${n} background ${n === 1 ? "task" : "tasks"}`;
/** "2 sub-agents and 1 background task": what lost contact, as the notice names it. */
const lost = (sub: number, background: number) =>
  [sub > 0 && agents(sub), background > 0 && tasks(background)]
    .filter(Boolean)
    .join(" and ");

/**
 * The tray's neutral notice after ticketd quit while sub-agents or background
 * tasks ran: nothing waits for the person, so no dot and no button. It says
 * what the next message does: tells the harness, which can resume the
 * sub-agents (Claude Code) or cannot (Codex), and can check on the tasks.
 */
export function RestartNotice({
  notice,
  harness,
}: {
  notice: NonNullable<ChatState["restart_notice"]>;
  harness: string;
}) {
  const n = notice.sub_agents.length;
  const m = notice.background_tasks.length;
  if (n === 0 && m === 0) return null;
  const resume = notice.resume && n > 0;
  return (
    <section className="chat-restart-notice" role="status">
      <p className="chat-restart-notice-title">
        <Unplug size={16} aria-hidden />
        <span>{`${lost(n, m)} lost contact when ticketd quit`}</span>
      </p>
      <p className="chat-restart-notice-body">
        {`Your next message tells ${harness}${resume ? `, which can resume ${n === 1 ? "it" : "them"}` : m > 0 ? ", so it can check on them" : ""}.`}
      </p>
    </section>
  );
}

/** "2 lost sub-agents", "2 lost background tasks", or both. */
const noteWords = (note: MessageNote) =>
  [
    note.sub_agents.length > 0 &&
      `${note.sub_agents.length} lost ${note.sub_agents.length === 1 ? "sub-agent" : "sub-agents"}`,
    note.background_tasks.length > 0 &&
      `${note.background_tasks.length} lost background ${note.background_tasks.length === 1 ? "task" : "tasks"}`,
  ]
    .filter(Boolean)
    .join(" and ");

/**
 * Under a sent message: what ticketd added to it, one line that opens to the
 * exact note, so nothing is sent in the person's name unseen.
 */
export function NoteCaption({ note }: { note: MessageNote }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <>
      <div className="chat-caption">
        <button
          type="button"
          className="chat-note-caption"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => setOpen(!open)}
        >
          <Info size={14} aria-hidden />
          {`With a note on ${noteWords(note)}`}
          <ChevronDown size={14} aria-hidden />
        </button>
      </div>
      {open && (
        <figure id={id} className="chat-brief chat-note-sent">
          <blockquote className="chat-brief-text">{note.text}</blockquote>
        </figure>
      )}
    </>
  );
}
