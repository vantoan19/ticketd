import { useContext, useRef } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ChatDetail } from "@/features/chats/ChatDetail";
import {
  ChatClientContext,
  unavailableChatClient,
} from "@/features/chats/client-core";
import type { ChatClient, ChatSnapshot } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { NewChat } from "@/features/chats/NewChat";
import { BesideTicket } from "@/features/tickets/navigation";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { buildingClient } from "./building-client";
import { same, type Draft } from "./draft-model";
import { suggestions, type Suggested } from "./suggestions";

/** The apps whose Chat can be limited to one draft. */
const BUILDERS = ["claude-code", "codex"];

const nothing = () => {};

/**
 * The builder's Chat: a Chat of the app like any other, limited to this draft.
 * Above its message box wait what it changed and what you can ask for.
 */
export function BuilderChat({
  draftId,
  chatId,
  draft,
  type,
  changes,
  onReview,
}: {
  draftId: string;
  chatId: string | null;
  draft: Draft;
  /** The ticket type on screen. */
  type: string | undefined;
  changes: number;
  onReview: () => void;
}) {
  const client = useContext(ChatClientContext);
  const wrote = useWrote();
  const column = useRef<HTMLElement>(null);
  const building = buildingClient(client, draftId);
  const draftKey = `template:${draftId}`;

  /** Puts a suggestion in the message box; sending it stays with you. */
  function choose(from: ChatClient, key: string, words: string) {
    if (!draftOf(from, key).setText(words, [])) return;
    column.current?.querySelector("textarea")?.focus();
  }

  // Spans: a Chat draws its notice inside a paragraph.
  const review = changes > 0 && (
    <span className="tpl-changed" role="status">
      <span>
        <strong>
          {changes === 1 ? "1 change" : `${changes} changes`} in the draft
        </strong>
        <span>Your Workspace stays the same.</span>
      </span>
      <Button type="button" variant="outline" size="compact" onClick={onReview}>
        Review changes
      </Button>
    </span>
  );
  const chips = (list: Suggested[], from: ChatClient, key: string) =>
    list.length > 0 && (
      <span className="tpl-asks" role="group" aria-label="Suggested">
        {list.map(({ words }) => (
          <Button
            key={words}
            type="button"
            variant="outline"
            size="compact"
            onClick={() => choose(from, key, words)}
          >
            {words}
          </Button>
        ))}
      </span>
    );
  const pane = {
    expanded: false,
    single: true,
    onExpand: nothing,
    onReturn: nothing,
    onClose: nothing,
  };
  const empty = !draft.types.length && !draft.workflows.length;
  const offered = suggestions(draft);

  /** What the Chat says about the draft, without what you have asked already. */
  const notice = (snapshot: ChatSnapshot) => {
    const asked = snapshot.items.flatMap((item) =>
      item.kind === "user" ? [item.text] : [],
    );
    return (
      <span className="tpl-over">
        {review}
        {chips(
          empty
            ? []
            : offered.filter(
                ({ words }) => !asked.some((one) => same(one, words)),
              ),
          client,
          chatId!,
        )}
      </span>
    );
  };

  return (
    <section className="tpl-chat" aria-label="Chat" ref={column}>
      {client === unavailableChatClient ? (
        review
      ) : (
        // Beside what it builds, a Chat has no tabs of its own.
        <BesideTicket.Provider value={draftId}>
          <div className="chat-layout">
            {chatId ? (
              <ChatDetail key={chatId} {...pane} id={chatId} notice={notice} />
            ) : (
              <ChatClientContext.Provider value={building}>
                <NewChat
                  {...pane}
                  resting
                  only={BUILDERS}
                  draftId={draftKey}
                  onCreated={() => void wrote()}
                  guide={{
                    heading: empty
                      ? "What is it for?"
                      : type
                        ? `How should ${type} tickets work?`
                        : "What should be different?",
                    placeholder: empty
                      ? "Say what kind of work it is"
                      : "Say what should be different",
                    above: review,
                    below: (
                      <div className="tpl-suggested">
                        <p>Suggested</p>
                        <ul>
                          {offered.map(({ words, icon }) => (
                            <li key={words}>
                              <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                onClick={() =>
                                  choose(building, draftKey, words)
                                }
                              >
                                <DesktopIcon name={icon} size={16} />
                                {words}
                              </Button>
                            </li>
                          ))}
                        </ul>
                      </div>
                    ),
                  }}
                />
              </ChatClientContext.Provider>
            )}
          </div>
        </BesideTicket.Provider>
      )}
    </section>
  );
}
