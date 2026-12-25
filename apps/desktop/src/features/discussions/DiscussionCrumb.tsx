/** The way back from a discussion's Chat to the passage or File location it is about. */
import { Tooltip } from "@/components/ui/tooltip";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { useAskedPlace } from "@/features/chats/use-agent-records";
import type { ChatSource } from "@/lib/api/agent-requests";
import { SOURCE_WORDS } from "./open-source";
import { useDiscussionReturn } from "./use-discussion-return";

export function DiscussionCrumb({
  source,
  openTicket,
}: {
  source: ChatSource;
  openTicket: ((reference: string) => void) | null;
}) {
  const { back, viewer } = useDiscussionReturn(openTicket);
  const words = SOURCE_WORDS[source.source.kind];
  const title = useAskedPlace(source.discussion_id)?.title;
  const name = title ?? source.ticket_reference ?? words.name;
  return (
    <>
      <Button
        variant="ghost"
        size="control"
        data-agent-crumb=""
        aria-label={words.back}
        onClick={() => back(source)}
      >
        <DesktopIcon name="ArrowLeft" size={16} />
        <Tooltip content={name} overflowOnly>
          <span className="truncate">{name}</span>
        </Tooltip>
      </Button>
      <span className="agent-seam" aria-hidden />
      {viewer}
    </>
  );
}
