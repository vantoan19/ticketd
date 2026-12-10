import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TicketDetails } from "@/features/tickets/TicketDetails";
import {
  markReady,
  type FollowedMention,
} from "@/features/tickets/useTicketWorkspace";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";

/**
 * A ticket opened from a Chat, beside it: the ticket workspace's own detail
 * with no list behind it, so it shows no list position or Previous and Next.
 * Closing, with × or Escape, is the Chat's to handle.
 */
export function ChatTicketPane({
  reference,
  chatTitle,
  docked = true,
  projects,
  plans,
  embedded = false,
  onSelect,
  onExpand,
  onClose,
}: {
  reference: string;
  /** The Chat the ticket sits beside; where it replaces the Chat, its way back. */
  chatTitle: string;
  /** Whether the ticket pane sits side-by-side right of the Chat (not stacked over it). */
  docked?: boolean;
  projects: readonly Project[];
  plans: Plan[];
  /** True when mounted inside the unified Artifact Inspector (no duplicate border or global Escape). */
  embedded?: boolean | undefined;
  /** Another ticket was opened from this one. */
  onSelect: (reference: string) => void;
  /** Take the ticket to the ticket workspace at full width. */
  onExpand: () => void;
  onClose: () => void;
}) {
  const projectList = useMemo(() => [...projects], [projects]);
  // A followed mention is kept as the ticket workspace keeps it: not shown
  // until its ticket is ready, ended by an ordinary selection, and gone when
  // another ticket takes the pane.
  const [mention, setMention] = useState<FollowedMention | null>(null);
  const [mentionFor, setMentionFor] = useState(reference);
  if (mentionFor !== reference) {
    setMentionFor(reference);
    if (mention && mention.reference !== reference) setMention(null);
  }
  // The same guards as the ticket workspace's Escape: not while typing, and
  // not for a menu or dialog, which close themselves first. Attached on window
  // so Escape closes the ticket even when focus moved to the Chat pane or chip.
  const paneRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  useLayoutEffect(() => {
    closeRef.current = onClose;
  });
  useEffect(() => {
    if (embedded) return;
    const onKey = (event: KeyboardEvent) => {
      if (!paneRef.current || paneRef.current.closest("[hidden]")) return;
      const target = event.target;
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat ||
        !(target instanceof HTMLElement) ||
        target.isContentEditable ||
        target.closest(
          "input, textarea, select, [role=combobox], [role=menu], [role=dialog], [role=alertdialog], [data-slot=popover-content]",
        )
      )
        return;
      event.preventDefault();
      closeRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [embedded]);
  return (
    <div
      className="chat-beside-ticket"
      ref={paneRef}
      data-embedded={embedded ? "" : undefined}
    >
      <StatusLineRegion>
        <TicketDetails
          selected={reference}
          {...(embedded && { embedded })}
          mention={mention}
          expanded={false}
          docked={docked}
          onExpand={onExpand}
          onReturn={onClose}
          setSelected={(next, target) => {
            if (!next) return onClose();
            setMention(
              target ? { ...target, key: Date.now(), ready: false } : null,
            );
            onSelect(next);
          }}
          onMentionReady={(ready) =>
            setMention((current) => markReady(current, ready))
          }
          onClearMention={() => setMention(null)}
          projects={projectList}
          plans={plans}
          returnLabel="Chats"
          backTo={chatTitle}
        />
      </StatusLineRegion>
    </div>
  );
}
