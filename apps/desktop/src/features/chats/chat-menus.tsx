import { useSaveChatFile } from "@/features/artifacts/save-as-artifact";
import type { ReactNode } from "react";
import {
  ArrowDown,
  ArrowRightToLine,
  ArrowUp,
  ArrowUpRight,
  Columns2,
  Copy,
  CornerUpRight,
  FileDiff,
  FolderOpen,
  Link2,
  ListX,
  Pencil,
  ScrollText,
  Settings,
  ShieldCheck,
  Trash2,
  Unlink,
  X,
  Box,
} from "@/lib/icons";
import { menuGroupSeparators, useMenuParts } from "@/components/ui/menu-parts";
import type { ChatMenuActions } from "@/features/chats/chat-menu-actions";
import { fileManagerName } from "@/lib/platform";

/** Show in Finder and Copy path: shared by every row that names a file. */
export function PathRows({
  path,
  actions,
  reveal = true,
}: {
  path: string;
  actions: ChatMenuActions;
  reveal?: boolean;
}) {
  const { Item } = useMenuParts();
  return (
    <>
      {reveal && (
        <Item onSelect={() => void actions.reveal(path, true)}>
          <FolderOpen aria-hidden />
          Show in {fileManagerName()}
        </Item>
      )}
      <Item onSelect={() => void actions.copy("Path", path)}>
        <Copy aria-hidden />
        Copy path
      </Item>
    </>
  );
}

/** A Chat file, diff or log tab, or the Main Chat tab (`main`). */
export function FileTabRows({
  main,
  path,
  actions,
  onClose,
  onCloseOthers,
  onCloseRight,
  canCloseOthers,
  canCloseRight,
}: {
  main: boolean;
  /** Absolute; absent for a tab with no file on disk. */
  path?: string | undefined;
  actions: ChatMenuActions;
  onClose: () => void;
  onCloseOthers: () => void;
  onCloseRight: () => void;
  canCloseOthers: boolean;
  canCloseRight: boolean;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      {main ? (
        <Item disabled reason="Main Chat always stays open.">
          <X aria-hidden />
          Close tab
        </Item>
      ) : (
        <Item onSelect={onClose}>
          <X aria-hidden />
          Close tab
        </Item>
      )}
      <Item disabled={!canCloseOthers} onSelect={onCloseOthers}>
        <ListX aria-hidden />
        Close other tabs
      </Item>
      <Item disabled={!canCloseRight} onSelect={onCloseRight}>
        <ArrowRightToLine aria-hidden />
        Close tabs to the right
      </Item>
      {path && (
        <>
          <Separator />
          <PathRows path={path} actions={actions} />
        </>
      )}
    </>
  );
}

/** A sub-agent node in the Agents Tree. */
export function SubAgentRows({
  running,
  needsApproval,
  linkedTickets,
  finalResponse,
  actions,
  onShow,
  onOpenTicket,
  onApproval,
}: {
  running: boolean;
  /** It is waiting on an approval itself. */
  needsApproval: boolean;
  /** Tickets linked to this sub-agent when available. */
  linkedTickets?:
    readonly { reference: string; trashed?: boolean }[] | undefined;
  /** Its last complete response, when it has one. */
  finalResponse: string | undefined;
  actions: ChatMenuActions;
  onShow: () => void;
  onOpenTicket?: ((reference: string) => void) | undefined;
  onApproval: () => void;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const visibleTickets = (linkedTickets ?? []).filter(
    (ticket) => !ticket.trashed,
  );
  return (
    <>
      <Item onSelect={onShow}>
        <ScrollText aria-hidden />
        Show transcript
        <Shortcut>↵</Shortcut>
      </Item>
      {onOpenTicket &&
        visibleTickets.map((ticket) => (
          <Item
            key={ticket.reference}
            onSelect={() => onOpenTicket(ticket.reference)}
          >
            <Columns2 aria-hidden />
            Open {ticket.reference} beside Chat
          </Item>
        ))}
      {needsApproval && (
        <Item onSelect={onApproval}>
          <ShieldCheck aria-hidden />
          Go to approval
        </Item>
      )}
      <Separator />
      {running || finalResponse === undefined ? (
        <Item
          disabled
          reason={running ? "Available when it finishes." : "It gave none."}
        >
          <Copy aria-hidden />
          Copy final response
        </Item>
      ) : (
        <Item onSelect={() => void actions.copy("Response", finalResponse)}>
          <Copy aria-hidden />
          Copy final response
        </Item>
      )}
    </>
  );
}

/** A file a turn changed, in the Chat's Files list or under a response. */
export function ChangedFileRows({
  relativePath,
  openPath,
  actions,
  onOpenInTab,
}: {
  relativePath: string;
  openPath: string;
  actions: ChatMenuActions;
  /** Absent where the Chat has no file tabs to open it in. */
  onOpenInTab?: (() => void) | undefined;
}) {
  const { Item, Separator } = useMenuParts();
  const save = useSaveChatFile()({ kind: "path", path: openPath });
  return (
    <>
      {onOpenInTab && (
        <>
          <Item onSelect={onOpenInTab}>
            <FileDiff aria-hidden />
            Open in Chat tab
          </Item>
          <Separator />
        </>
      )}
      <Item onSelect={() => void actions.copy("Path", relativePath)}>
        <Copy aria-hidden />
        Copy relative path
      </Item>
      <Item onSelect={() => void actions.reveal(openPath, true)}>
        <FolderOpen aria-hidden />
        Show in {fileManagerName()}
      </Item>
      {save && (
        <Item onSelect={save}>
          <Box aria-hidden />
          Save as Artifact…
        </Item>
      )}
    </>
  );
}

/** The Chat's folder (a Managed Worktree when it is one). */
export function FolderRows({
  path,
  branch,
  missing,
  actions,
  onManage,
}: {
  path: string;
  branch: string | undefined;
  missing: boolean;
  actions: ChatMenuActions;
  /** Absent where Settings cannot be opened from here. */
  onManage?: (() => void) | undefined;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      {!missing && (
        <Item onSelect={() => void actions.reveal(path)}>
          <FolderOpen aria-hidden />
          Show in {fileManagerName()}
        </Item>
      )}
      <Item onSelect={() => void actions.copy("Path", path)}>
        <Copy aria-hidden />
        Copy path
      </Item>
      {branch && (
        <Item onSelect={() => void actions.copy("Branch name", branch)}>
          <Copy aria-hidden />
          Copy branch name
        </Item>
      )}
      {onManage && (
        <>
          <Separator />
          <Item onSelect={onManage}>
            <Settings aria-hidden />
            Manage worktrees…
          </Item>
        </>
      )}
    </>
  );
}

/** A record linked to the Chat. */
export function LinkChipRows({
  openLabel,
  reference,
  markdown,
  actions,
  onOpen,
  onOpenInAll,
  onRemove,
}: {
  openLabel: string;
  reference: string | undefined;
  markdown: string | undefined;
  actions: ChatMenuActions;
  onOpen: (() => void) | undefined;
  onOpenInAll: (() => void) | undefined;
  onRemove: (() => void) | undefined;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const sep = menuGroupSeparators([
    [onOpen, onOpenInAll].filter(Boolean).length,
    [reference, markdown].filter(Boolean).length,
    onRemove ? 1 : 0,
  ]);
  return (
    <>
      {onOpen && (
        <Item onSelect={onOpen}>
          <Columns2 aria-hidden />
          {openLabel}
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {onOpenInAll && (
        <Item onSelect={onOpenInAll}>
          <ArrowUpRight aria-hidden />
          Open in All tickets
        </Item>
      )}
      {sep[1] && <Separator />}
      {reference && (
        <Item onSelect={() => void actions.copy("Reference", reference)}>
          <Copy aria-hidden />
          Copy reference
        </Item>
      )}
      {markdown && (
        <Item onSelect={() => void actions.copy("Markdown link", markdown)}>
          <Link2 aria-hidden />
          Copy Markdown link
        </Item>
      )}
      {onRemove && (
        <>
          {sep[2] && <Separator />}
          <Item variant="destructive" onSelect={onRemove}>
            <Unlink aria-hidden />
            Remove link
          </Item>
        </>
      )}
    </>
  );
}

/** A message waiting in the composer's queue. */
export function QueuedRows({
  canSendNow,
  sendLabel = "Send now",
  canEdit,
  canRemove,
  move,
  onSendNow,
  onEdit,
  onRemove,
}: {
  canSendNow: boolean;
  sendLabel?: string | undefined;
  canEdit: boolean;
  canRemove: boolean;
  move: { up: boolean; down: boolean; run: (by: -1 | 1) => void } | undefined;
  onSendNow: () => void;
  onEdit: () => void;
  onRemove: () => void;
}): ReactNode {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      {canSendNow && (
        <Item onSelect={onSendNow}>
          <CornerUpRight aria-hidden />
          {sendLabel}
        </Item>
      )}
      {canEdit && (
        <Item onSelect={onEdit}>
          <Pencil aria-hidden />
          Edit in the message box
        </Item>
      )}
      {move && (
        <>
          {(canSendNow || canEdit) && <Separator />}
          <Item disabled={!move.up} onSelect={() => move.run(-1)}>
            <ArrowUp aria-hidden />
            Move up
          </Item>
          <Item disabled={!move.down} onSelect={() => move.run(1)}>
            <ArrowDown aria-hidden />
            Move down
          </Item>
        </>
      )}
      {(canSendNow || canEdit || move) && <Separator />}
      <Item variant="destructive" disabled={!canRemove} onSelect={onRemove}>
        <Trash2 aria-hidden />
        Remove from queue
      </Item>
    </>
  );
}
