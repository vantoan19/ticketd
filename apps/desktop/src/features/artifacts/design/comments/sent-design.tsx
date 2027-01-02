/** What a message sent from a Design carried: its context line in the Chat. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { DesignSentLine } from "@/lib/api/design-requests";

export function SentDesign({ design }: { design: DesignSentLine }) {
  return (
    <span className="chat-sent-notes">
      <DesktopIcon name="Box" size={14} />
      {design.title} v{design.number} · {design.line}
    </span>
  );
}
