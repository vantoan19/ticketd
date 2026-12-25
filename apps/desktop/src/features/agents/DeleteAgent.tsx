import { useRef, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import type { Agent } from "@/features/agents/client";
import { automationsClient } from "@/features/automations/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

/** The page's More menu. Deleting is its one action, asked first. */
export function DeleteAgent({
  agent,
  onDeleted,
}: {
  agent: Agent;
  onDeleted: () => void;
}) {
  const wrote = useWrote();
  const more = useRef<HTMLButtonElement>(null);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<string>();
  const remove = () => {
    setBusy(true);
    setRefused(undefined);
    automationsClient.deleteAgent(agent.id).then(
      () => {
        setAsking(false);
        onDeleted();
        void wrote();
      },
      (reason: unknown) => {
        setBusy(false);
        // A refusal is the workspace's own sentence: what to change first.
        setRefused(
          typeof reason === "string"
            ? reason
            : describeFailure(reason, "delete the Agent").sentence,
        );
      },
    );
  };
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton ref={more} label="Agent actions">
            <DesktopIcon name="Ellipsis" />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" aria-label="Agent actions">
          <DropdownMenuItem
            variant="destructive"
            onSelect={() => {
              setRefused(undefined);
              setAsking(true);
            }}
          >
            <DesktopIcon name="Trash2" />
            Delete Agent…
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <DialogShell
        size="sm"
        open={asking}
        onOpenChange={setAsking}
        title={`Delete ${agent.name}?`}
        primaryLabel="Delete Agent"
        primaryVariant="destructive"
        blockedReason={null}
        busy={busy}
        error={refused}
        returnFocus={more}
        onSubmit={remove}
      >
        <p>
          Everything {agent.name} remembers is deleted too. Chats and answers
          stay.
        </p>
      </DialogShell>
    </>
  );
}
