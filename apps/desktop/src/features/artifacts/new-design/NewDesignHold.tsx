import { useState } from "react";
import { Button } from "@/components/ui/button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatClient } from "@/features/chats/client-core";
import { describeFailure } from "@/lib/api/describe-failure";
import { designNewRead } from "@/lib/api/design-new";
import { skip, useRead } from "@/lib/workspace-reads";
import "./new-design.css";

/** What is sent to the Chat to take a stopped New Design up again. */
const GO_ON = "Continue with the remaining screens.";

/**
 * A New Design that was stopped after its first screens: the work is kept, and
 * Continue asks its Chat for the rest.
 */
export function NewDesignHold({ chatId }: { chatId: string | null }) {
  const found = useRead(designNewRead, chatId ?? skip).value;
  const chats = useChatClient();
  const statusLine = useStatusLine();
  const [sending, setSending] = useState(false);
  if (!chatId || !found?.stopped || !found.attempt_id || found.artifact_id)
    return null;
  const { screens } = found;

  async function goOn() {
    setSending(true);
    try {
      await chats.send(chatId!, GO_ON);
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
      <Button variant="edge" size="control" busy={sending} onClick={goOn}>
        Continue
      </Button>
    </div>
  );
}
