import { useId, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useChatClient } from "@/features/chats/client";
import { AccessDetails } from "@/features/chats/handover/AccessDetails";
import type { HandoverSent } from "@/features/chats/handover/commands";
import { useReading } from "@/features/chats/use-transcript-scroll";
import { describeFailure } from "@/lib/api/describe-failure";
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
  const [failure, setFailure] = useState<string>();
  return (
    <>
      <button
        type="button"
        className="chat-sent-notes"
        aria-expanded={open}
        aria-controls={open && (sent || failure) ? list : undefined}
        onClick={(event) => {
          const button = event.currentTarget;
          // The row stays where it was clicked, and the Chat stops following.
          reading.keep(button, open ? undefined : list);
          setOpen(!open);
          if (!open && !sent) {
            setFailure(undefined);
            void client
              .handoverSent?.(handoverId)
              .then(setSent, (error: unknown) =>
                setFailure(
                  describeFailure(error, "read the handoff details").sentence,
                ),
              );
          }
        }}
      >
        {parts === 0
          ? "Handoff details"
          : parts === 1
            ? "1 thing sent with this"
            : `${parts} things sent with this`}
        <DesktopIcon name={open ? "ChevronDown" : "ChevronRight"} size={12} />
      </button>
      {open && (sent || failure) && (
        <div className="handover-sent" id={list}>
          {failure && <p role="status">{failure}</p>}
          {!!sent?.sections.length && (
            <ul>
              {sent.sections.map((part) => (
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
          {sent?.access && (
            <>
              <AccessDetails
                access={sent.access}
                heading="Access when approved"
              />
              <small>Recorded when you chose Send or Start.</small>
            </>
          )}
          {sent && !sent.access && (
            <p>Access details weren’t recorded for this handoff.</p>
          )}
        </div>
      )}
    </>
  );
}
