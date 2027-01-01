import { useState, useSyncExternalStore, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatClient } from "@/features/chats/client-core";
import { useChat } from "@/features/chats/use-chats";
import { useOptionalMainObjectTabs } from "@/features/tabs/main-object-tabs-context";
import { describeFailure } from "@/lib/api/describe-failure";
import { designNewRead } from "@/lib/api/design-new";
import { skip, useRead } from "@/lib/workspace-reads";
import "./new-design.css";

/** What is sent to the Chat to take a stopped New Design up again. */
const GO_ON = "Continue with the remaining screens.";

const subscribeNone = () => () => {};
const noTabs = () => null;

/** In a Chat: only where its tab "New Design" is open, so that no other Chat reads. */
function useNewDesignTab(chatId: string) {
  const store = useOptionalMainObjectTabs()?.registry.forOwner({
    kind: "chat",
    id: chatId,
  });
  const tabs = useSyncExternalStore(
    store?.subscribe ?? subscribeNone,
    store?.snapshot ?? noTabs,
  );
  return tabs?.open.some((tab) => tab.kind === "new-design");
}

export function NewDesignHoldForTab({ chatId }: { chatId: string }) {
  return useNewDesignTab(chatId) ? <NewDesignHold chatId={chatId} /> : null;
}

type SkipProps = { chatId: string; busy: boolean; onSkip: () => void };

/** Only the initial questions, before the first screen, are optional. */
export function NewDesignSkip({ chatId, busy, onSkip }: SkipProps) {
  return useNewDesignTab(chatId) ? (
    <SkipQuestion chatId={chatId} busy={busy} onSkip={onSkip} />
  ) : null;
}

function SkipQuestion({ chatId, busy, onSkip }: SkipProps) {
  const found = useRead(designNewRead, chatId).value;
  if (
    !found?.asked ||
    found.artifact_id ||
    found.stopped ||
    found.screens !== 0
  )
    return null;
  return (
    <Button
      type="button"
      size="compact"
      variant="ghost"
      disabled={busy}
      onClick={onSkip}
    >
      Skip
    </Button>
  );
}

/**
 * A New Design that was stopped after its first screens: the work is kept, and
 * Continue asks its Chat for the rest.
 */
export function NewDesignHold({
  chatId,
  fallback = null,
}: {
  chatId: string | null;
  fallback?: ReactNode;
}) {
  const found = useRead(designNewRead, chatId ?? skip).value;
  if (!chatId || !found?.stopped || !found.attempt_id || found.artifact_id)
    return fallback;
  return <Hold chatId={chatId} screens={found.screens} fallback={fallback} />;
}

function Hold({
  chatId,
  screens,
  fallback,
}: {
  chatId: string;
  screens: number;
  fallback: ReactNode;
}) {
  const activity = useChat(chatId).snapshot?.chat.activity;
  const chats = useChatClient();
  const statusLine = useStatusLine();
  const [sending, setSending] = useState(false);
  // Continue starts a new turn, so the one that wrote has to have ended.
  if (!activity || activity === "working" || activity === "waiting")
    return fallback;

  async function goOn() {
    setSending(true);
    try {
      await chats.send(chatId, GO_ON);
    } catch (reason) {
      statusLine.show({
        tone: "error",
        message: describeFailure(reason, "continue the Design").sentence,
      });
    } finally {
      setSending(false);
    }
  }

  return (
    <div className="new-design-hold" role="status">
      <div>
        <strong>
          Stopped after {screens} {screens === 1 ? "screen" : "screens"}
        </strong>
        <p>Your work is here. Continue in a new turn.</p>
      </div>
      <Button variant="edge" size="compact" busy={sending} onClick={goOn}>
        Continue
      </Button>
    </div>
  );
}
