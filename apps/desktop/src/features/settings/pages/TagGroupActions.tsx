import { useId, useRef, useState, type ReactNode } from "react";
import {
  ArrowDown,
  ArrowUp,
  Ellipsis,
  Pencil,
  SlidersHorizontal,
  Trash2,
} from "@/features/settings/icons";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  type TicketTagGroup,
} from "@/lib/api/ticket-tag-groups";
import { useWrote } from "@/lib/workspace-reads";

export function TagGroupActions({
  group,
  blocked,
  busy,
  canMoveUp,
  canMoveDown,
  onMoveUp,
  onMoveDown,
  onRemove,
  onEditScope,
  lookItems,
}: {
  group: TicketTagGroup;
  blocked: string | null;
  busy: boolean;
  canMoveUp: boolean;
  canMoveDown: boolean;
  onMoveUp: () => void;
  onMoveDown: () => void;
  onRemove: () => void;
  onEditScope: (opener: React.RefObject<HTMLElement | null>) => void;
  lookItems?: ReactNode;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [renaming, setRenaming] = useState<TicketTagGroup | null>(null);
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton
            ref={trigger}
            label={`${group.name} actions`}
            size="icon-row-action"
            disabled={blocked !== null}
          >
            <Ellipsis aria-hidden />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuGroup>
            {lookItems}
            <DropdownMenuItem
              disabled={busy}
              onSelect={() => setRenaming(group)}
            >
              <Pencil aria-hidden="true" />
              Rename…
            </DropdownMenuItem>
            <DropdownMenuItem
              disabled={busy}
              onSelect={() => onEditScope(trigger)}
            >
              <SlidersHorizontal aria-hidden="true" />
              Edit scope…
            </DropdownMenuItem>
          </DropdownMenuGroup>
          <DropdownMenuSeparator />
          <DropdownMenuGroup>
            <DropdownMenuItem onSelect={onMoveUp} disabled={busy || !canMoveUp}>
              <ArrowUp aria-hidden="true" />
              Move up
            </DropdownMenuItem>
            <DropdownMenuItem
              onSelect={onMoveDown}
              disabled={busy || !canMoveDown}
            >
              <ArrowDown aria-hidden="true" />
              Move down
            </DropdownMenuItem>
          </DropdownMenuGroup>
          <DropdownMenuSeparator />
          <DropdownMenuGroup>
            <DropdownMenuItem
              variant="destructive"
              disabled={busy}
              onSelect={onRemove}
            >
              <Trash2 aria-hidden="true" />
              Remove group
            </DropdownMenuItem>
          </DropdownMenuGroup>
        </DropdownMenuContent>
      </DropdownMenu>
      {renaming && (
        <RenameTagGroup
          group={renaming}
          blocked={blocked}
          opener={trigger}
          onClose={() => setRenaming(null)}
        />
      )}
    </>
  );
}

function RenameTagGroup({
  group,
  blocked,
  opener,
  onClose,
}: {
  group: TicketTagGroup;
  blocked: string | null;
  opener: React.RefObject<HTMLElement | null>;
  onClose: () => void;
}) {
  const id = useId();
  const [name, setName] = useState(group.name);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const wrote = useWrote();
  async function rename() {
    if (pending || blocked !== null || !name.trim()) return;
    setPending(true);
    setError("");
    try {
      await ticketTagGroupsClient.rename(group, name);
      await wrote();
      onClose();
    } catch (reason) {
      const failure = describeFailure(reason, "rename the group", {
        readable: true,
      });
      setError(`${failure.title}. ${failure.sentence}`);
    } finally {
      setPending(false);
    }
  }
  return (
    <DialogShell
      open
      title="Rename group"
      primaryLabel="Rename group"
      blockedReason={blocked ?? (name.trim() ? null : "")}
      error={error}
      busy={pending}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      onSubmit={() => void rename()}
      returnFocus={opener}
    >
      <FieldGroup>
        <Field>
          <FieldLabel htmlFor={id}>Group name</FieldLabel>
          <Input
            id={id}
            value={name}
            maxLength={100}
            disabled={pending || blocked !== null}
            onChange={(event) => setName(event.target.value)}
          />
        </Field>
      </FieldGroup>
    </DialogShell>
  );
}
