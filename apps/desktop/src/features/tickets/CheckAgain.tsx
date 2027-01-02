/** A check that no longer counts for what is linked: what changed, and asking again. */
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatRequests } from "@/features/chats/use-chats";
import type { Ticket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { stepsClient } from "@/lib/api/steps";
import { useWrote } from "@/lib/workspace-reads";

export function CheckAgainButton({ ticket }: { ticket: Ticket }) {
  const [busy, setBusy] = useState(false);
  const { requestChat } = useChatRequests();
  const { show } = useStatusLine();
  const wrote = useWrote();
  const visit = ticket.place?.visit?.id;

  async function checkAgain(visit: string) {
    setBusy(true);
    try {
      const started = await stepsClient.checkAgain(crypto.randomUUID(), {
        reference: ticket.reference,
        visit,
      });
      // An app that works only with you: its Chat is yours to write in.
      if (started.kind === "yours_to_drive" && started.chat_id)
        requestChat({
          kind: "open",
          chatId: started.chat_id,
          retention: "active",
          from: ticket.reference,
          beside: true,
        });
      await wrote();
    } catch (reason) {
      const failure = describeFailure(reason, "check this again");
      show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
      });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Button
      type="button"
      size="compact"
      busy={busy}
      disabled={visit === undefined}
      onClick={() => visit && void checkAgain(visit)}
    >
      <DesktopIcon name="RotateCw" size={14} />
      Check again
    </Button>
  );
}
