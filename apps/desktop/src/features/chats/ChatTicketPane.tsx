import { useMemo, type KeyboardEvent } from "react";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TicketDetails } from "@/features/tickets/TicketDetails";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";

const nothing = () => {};

/**
 * A ticket opened from a Chat, beside it: the ticket workspace's own detail
 * with no list behind it, so it shows no list position or Previous and Next.
 * Closing, with × or Escape, is the Chat's to handle.
 */
export function ChatTicketPane({
  reference,
  projects,
  plans,
  onSelect,
  onExpand,
  onClose,
}: {
  reference: string;
  projects: readonly Project[];
  plans: Plan[];
  /** Another ticket was opened from this one. */
  onSelect: (reference: string) => void;
  /** Take the ticket to the ticket workspace at full width. */
  onExpand: () => void;
  onClose: () => void;
}) {
  const projectList = useMemo(() => [...projects], [projects]);
  // The same guards as the ticket workspace's Escape: not while typing, and
  // not for a menu or dialog, which close themselves first.
  const closeOnEscape = (event: KeyboardEvent<HTMLElement>) => {
    const target = event.target;
    if (
      event.key !== "Escape" ||
      event.defaultPrevented ||
      event.nativeEvent.isComposing ||
      event.repeat ||
      !(target instanceof HTMLElement) ||
      target.isContentEditable ||
      target.closest(
        "input, textarea, select, [role=combobox], [role=menu], [role=dialog]",
      )
    )
      return;
    event.preventDefault();
    onClose();
  };
  return (
    <div className="chat-beside-ticket" onKeyDown={closeOnEscape}>
      <StatusLineRegion>
        <TicketDetails
          selected={reference}
          mention={null}
          expanded={false}
          onExpand={onExpand}
          onReturn={onClose}
          setSelected={(next) => (next ? onSelect(next) : onClose())}
          onMentionReady={nothing}
          onClearMention={nothing}
          projects={projectList}
          plans={plans}
          returnLabel="Chats"
        />
      </StatusLineRegion>
    </div>
  );
}
