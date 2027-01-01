import { useId, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useChatClient } from "@/features/chats/client";
import type { HandoverSent } from "@/features/chats/handover/commands";
import { useReading } from "@/features/chats/use-transcript-scroll";
import "./handover.css";

/** Under the first message after a handoff: what went with it, read when opened. */
export function SentAlong({
  handoverId,
  parts,
}: {
  handoverId: string;
  parts: number;
}) {
  const client = useChatClient();
  const reading = useReading();
  const list = useId();
  const [open, setOpen] = useState(false);
  const [sent, setSent] = useState<HandoverSent>();
  if (!parts) return null;
  return (
    <>
      <button
        type="button"
        className="chat-sent-notes"
        aria-expanded={open}
        aria-controls={open && sent ? list : undefined}
        onClick={(event) => {
          const button = event.currentTarget;
          // The row stays where it was clicked, and the Chat stops following.
          reading.keep(button, open ? undefined : list);
          setOpen(!open);
          if (!sent) void client.handoverSent?.(handoverId).then(setSent);
        }}
      >
        {parts === 1
          ? "1 thing sent with this"
          : `${parts} things sent with this`}
        <DesktopIcon name={open ? "ChevronDown" : "ChevronRight"} size={12} />
      </button>
      {open && sent && (
        <ul className="handover-sent" id={list}>
          {sent.map((part) => (
            <li key={part.id}>
              <small>
                {part.label}
                {part.source && ` · ${part.source}`}
              </small>
              <span>{part.text}</span>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
