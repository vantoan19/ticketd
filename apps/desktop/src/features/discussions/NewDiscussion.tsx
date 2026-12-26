/** The panel before a discussion starts: what it would be on, and the box for it. */
import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  PanelShell,
  QuoteHeader,
  type PanelChrome,
  type Quote,
} from "./PanelShell";

export function NewDiscussion({
  chrome,
  quote,
  clear,
  composer,
}: {
  chrome: PanelChrome;
  quote: Quote;
  /** Goes back to commenting on the whole source. */
  clear?: { label: string; run: () => void } | null | undefined;
  composer: (contextSlot: HTMLElement | null) => ReactNode;
}) {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  return (
    <PanelShell chrome={chrome} footer={composer(slot)}>
      <QuoteHeader
        quote={quote}
        jump={clear}
        aside={<span ref={setSlot} className="discussion-context-slot" />}
      />
      <div className="discussion-first">
        <p>
          <DesktopIcon name="MessageSquare" />
          <strong>Start a discussion</strong>
        </p>
        <p className="discussion-muted">
          Leave a comment or type @ to ask an Agent.
        </p>
      </div>
    </PanelShell>
  );
}
