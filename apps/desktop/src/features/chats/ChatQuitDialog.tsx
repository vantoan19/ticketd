import { Power } from "@/lib/icons";
import { DialogShell } from "@/components/ui/dialog-shell";
import type { Stopping } from "@/features/chats/client";
import { stoppingText } from "@/features/chats/stopping-text";
import "@/features/chats/chat-shell.css";

function quitText({ chats, runs }: Stopping) {
  const { subject, one } = stoppingText(chats, runs);
  const them = one ? "it" : "them";
  return `${subject} still working. Quitting stops ${them}. Closing the window instead keeps ${them} running.`;
}

export function ChatQuitDialog({
  open,
  quitting,
  onAnswer,
}: {
  open: boolean;
  quitting: Stopping;
  onAnswer: (quit: boolean) => void;
}) {
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onAnswer(false);
      }}
      size="sm"
      title="Quit ticketd?"
      primaryLabel="Quit"
      primaryIcon={<Power />}
      primaryVariant="destructive"
      blockedReason={null}
      onSubmit={() => onAnswer(true)}
    >
      <p className="chat-dialog-text">{quitText(quitting)}</p>
      <p className="chat-fine">
        History and queued messages are kept. Nothing restarts by itself next
        time.
      </p>
    </DialogShell>
  );
}
