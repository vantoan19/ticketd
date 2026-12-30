import { use, useState, type ReactNode } from "react";
import {
  ChatFeatureContext,
  ChatSummaryListContext,
  TicketAgentDigestContext,
} from "@/features/chats/chat-contexts";

/** A page that is hidden keeps the Chats it last showed: its rows name them and their agents, and nobody sees them. */
export function ChatFeatureWhileShown({
  shown,
  children,
}: {
  shown: boolean;
  children: ReactNode;
}) {
  const feature = use(ChatFeatureContext);
  const list = use(ChatSummaryListContext);
  const digest = use(TicketAgentDigestContext);
  const [last, setLast] = useState({ feature, list, digest });
  if (
    shown &&
    (last.feature !== feature || last.list !== list || last.digest !== digest)
  )
    setLast({ feature, list, digest });
  return (
    <ChatFeatureContext value={last.feature}>
      <ChatSummaryListContext value={last.list}>
        <TicketAgentDigestContext value={last.digest}>
          {children}
        </TicketAgentDigestContext>
      </ChatSummaryListContext>
    </ChatFeatureContext>
  );
}
