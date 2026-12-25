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
import { Textarea } from "@/components/ui/textarea";
import { agentsClient, type Agent } from "@/features/agents/client";
import { automationsClient } from "@/features/automations/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";

/** The page's More menu: what the person likes in their own Chats, and Delete. */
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
  /** The preferences being edited; null while the dialog is closed. */
  const [liked, setLiked] = useState<string | null>(null);
  const keep = (preferences: string) => {
    setBusy(true);
    setRefused(undefined);
    agentsClient.update(agent.id, { preferences }).then(
      () => {
        setBusy(false);
        setLiked(null);
        void wrote();
      },
      (reason: unknown) => {
        setBusy(false);
        setRefused(describeFailure(reason, "save the preferences").sentence);
      },
    );
  };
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
            onSelect={() => {
              setRefused(undefined);
              setLiked(agent.preferences);
            }}
          >
            <DesktopIcon name="NotebookPen" />
            Preferences…
          </DropdownMenuItem>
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
        variant="centered"
        size="sm"
        open={liked !== null}
        onOpenChange={(open) => !open && setLiked(null)}
        title={`Preferences for ${agent.name}`}
        description="For your own Chats. Automations don’t see these."
        primaryLabel="Save preferences"
        blockedReason={null}
        busy={busy}
        error={liked !== null ? refused : undefined}
        returnFocus={more}
        onSubmit={() => liked !== null && keep(liked)}
      >
        <Textarea
          aria-label="Preferences"
          value={liked ?? ""}
          onChange={(event) => setLiked(event.target.value)}
        />
      </DialogShell>
      <DialogShell
        variant="centered"
        size="sm"
        open={asking}
        onOpenChange={setAsking}
        title={`Delete ${agent.name}?`}
        primaryLabel="Delete Agent"
        primaryVariant="destructive"
        blockedReason={null}
        busy={busy}
        error={asking ? refused : undefined}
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
