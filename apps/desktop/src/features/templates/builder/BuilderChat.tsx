import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { ChatDetail } from "@/features/chats/ChatDetail";
import {
  ChatClientContext,
  unavailableChatClient,
} from "@/features/chats/client-core";
import { NewChat } from "@/features/chats/NewChat";
import { BesideTicket } from "@/features/tickets/navigation";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { buildingClient } from "./building-client";
// A Chat beside what it builds is drawn as a Chat in a tab is.
import "@/features/chats/chat-tab.css";

/** The apps whose Chat can be limited to one draft. */
const BUILDERS = ["claude-code", "codex"];

const nothing = () => {};

/**
 * The builder's Chat: a Chat of the app like any other, limited to this draft.
 * What it changed waits above the message box until you have looked at it.
 */
export function BuilderChat({
  draftId,
  chatId,
  changes,
  onReview,
}: {
  draftId: string;
  chatId: string | null;
  changes: number;
  onReview: () => void;
}) {
  const client = useContext(ChatClientContext);
  const wrote = useWrote();
  const review = changes > 0 && (
    <div className="tpl-changes" role="status">
      <p>
        <strong>
          {changes === 1 ? "1 change" : `${changes} changes`} in the draft
        </strong>
        <span>Your Workspace stays the same.</span>
      </p>
      <Button type="button" variant="outline" size="compact" onClick={onReview}>
        Review changes
      </Button>
    </div>
  );
  const pane = {
    expanded: false,
    single: true,
    onExpand: nothing,
    onReturn: nothing,
    onClose: nothing,
  };
  return (
    <section className="tpl-chat" aria-label="Chat">
      {client === unavailableChatClient ? (
        review
      ) : (
        // Beside what it builds, a Chat has no tabs of its own.
        <BesideTicket.Provider value={draftId}>
          <div className="chat-layout">
            {chatId ? (
              <ChatDetail key={chatId} {...pane} id={chatId} notice={review} />
            ) : (
              <ChatClientContext.Provider
                value={buildingClient(client, draftId)}
              >
                <NewChat
                  {...pane}
                  inTab
                  resting
                  only={BUILDERS}
                  draftId={`template:${draftId}`}
                  onCreated={() => void wrote()}
                />
                {review}
              </ChatClientContext.Provider>
            )}
          </div>
        </BesideTicket.Provider>
      )}
    </section>
  );
}
