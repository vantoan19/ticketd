/** The way back from a discussion's Chat to the passage or File location it is about. */
import { Tooltip } from "@/components/ui/tooltip";
import { ArrowLeft } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { useAskedPlace } from "@/features/chats/use-agent-records";
import type { ChatSource } from "@/lib/api/agent-requests";
import { SOURCE_WORDS, useOpenSource } from "./open-source";

export function DiscussionCrumb({
  source,
  openTicket,
}: {
  source: ChatSource;
  openTicket: ((reference: string) => void) | null;
}) {
  const { open, viewer } = useOpenSource(openTicket);
  const reference = source.ticket_reference;
  const words = SOURCE_WORDS[source.source.kind];
  const title = useAskedPlace(source.discussion_id)?.title;
  const name = title ?? reference ?? words.name;
  return (
    <>
      <Button
        variant="ghost"
        size="xs"
        aria-label={words.back}
        onClick={() => open(source.source, source.discussion_id, reference)}
      >
        <ArrowLeft aria-hidden />
        <Tooltip content={name} overflowOnly>
          <span className="truncate">{name}</span>
        </Tooltip>
        <span aria-hidden="true">/</span>
      </Button>
      {viewer}
    </>
  );
}
