import type { ChatSource } from "@/lib/api/agent-requests";
import { useOpenSource } from "./open-source";

/** The way from a discussion's Chat back to the discussion. */
export function useDiscussionReturn(
  openTicket: ((reference: string) => void) | null,
) {
  const { open, viewer } = useOpenSource(openTicket);
  return {
    viewer,
    back: (source: ChatSource) =>
      open(source.source, source.discussion_id, source.ticket_reference),
  };
}
