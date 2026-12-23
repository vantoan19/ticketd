/** The way back from a discussion's Chat to the passage or File location it is about. */
import { ArrowLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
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
  return (
    <>
      <Button
        variant="ghost"
        size="xs"
        aria-label={words.back}
        onClick={() => open(source.source, source.discussion_id, reference)}
      >
        <ArrowLeft aria-hidden />
        {reference ?? words.name}
        <span aria-hidden="true">/</span>
      </Button>
      {viewer}
    </>
  );
}
