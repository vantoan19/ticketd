import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import { noteChatsRead } from "./api";
import { chord } from "./chord";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useChatList } from "@/features/chats/use-chats";
import { skip, useRead } from "@/lib/workspace-reads";

/* The rows of the menus on boards and notes, for a ⋯ or a right-click menu. */

/** A board's card. Scratchpad is permanent: no rename. */
export function CardMenuRows({
  todayId,
  onOpen,
  onRename,
  onCopy,
  onTrash,
}: {
  onOpen: () => void;
  onRename?: (() => void) | undefined;
  onCopy: () => void;
  todayId?: string;
  onTrash?: (() => void) | undefined;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      <span hidden data-wb-menu />
      <Item onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" size={14} />
        Open
      </Item>
      <Separator />
      {onRename && (
        <Item onSelect={onRename}>
          <DesktopIcon name="Pencil" size={14} />
          Rename
        </Item>
      )}
      <Item onSelect={onCopy}>
        <DesktopIcon name="Link2" size={14} />
        Copy link
      </Item>
      {todayId && <TodayMenuItem kind="whiteboard" id={todayId} />}
      {onTrash && <TrashRows onTrash={onTrash} />}
    </>
  );
}

/** The last row of a menu on something that can go to Trash. */
function TrashRows({
  onTrash,
  label = "Move to Trash",
  shortcut,
}: {
  onTrash: () => void;
  label?: string;
  shortcut?: string;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  return (
    <>
      <Separator />
      <Item variant="destructive" onSelect={onTrash}>
        <DesktopIcon name="Trash2" size={14} />
        {label}
        {shortcut && <Shortcut>{shortcut}</Shortcut>}
      </Item>
    </>
  );
}

/** The open board's ⋯. */
export function BoardMenuRows({
  todayId,
  onRename,
  onSelectAll,
  onCopy,
  onTrash,
}: {
  onRename?: (() => void) | undefined;
  onSelectAll: () => void;
  onCopy: () => void;
  todayId?: string;
  onTrash?: (() => void) | undefined;
}) {
  const { Item, Shortcut } = useMenuParts();
  return (
    <>
      {onRename && (
        <Item onSelect={onRename}>
          <DesktopIcon name="Pencil" size={14} />
          Rename
          <Shortcut>F2</Shortcut>
        </Item>
      )}
      <Item onSelect={onSelectAll}>
        <DesktopIcon name="SquareMousePointer" size={14} />
        Select all
        <Shortcut>{chord("A")}</Shortcut>
      </Item>
      <Item onSelect={onCopy}>
        <DesktopIcon name="Link2" size={14} />
        Copy link
      </Item>
      {todayId && <TodayMenuItem kind="whiteboard" id={todayId} />}
      {onTrash && <TrashRows onTrash={onTrash} />}
    </>
  );
}

export type NoteActions = {
  /** How many notes the menu acts on. */
  count: number;
  trash: () => void;
  edit: () => void;
  color: () => void;
  tags: () => void;
  duplicate: () => void;
  copyLink: () => void;
  copyMarkdown: () => void;
  share: () => void;
  openChat: (chatId: string, title: string) => void;
  createTicket: () => void;
  createDocument: () => void;
  move: () => void;
};

export type GroupActions = { rename: () => void; ungroup: () => void };

/**
 * A note's menu, or a selection's. The bar's ⋯ leaves out what the bar already
 * offers (`full` is the right-click menu).
 */
export function NoteMenuRows({
  ids,
  full,
  actions,
  group,
}: {
  ids: readonly string[];
  full: boolean;
  actions: NoteActions;
  /** Offered when the notes are a whole group. */
  group: GroupActions | null;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const one = ids.length === 1;
  const linked = useRead(noteChatsRead, one ? ids[0]! : skip);
  const chats = useChatList("active", Boolean(linked.value?.length))?.chats;
  const mine = (linked.value ?? [])
    .flatMap((id) => chats?.filter((chat) => chat.id === id) ?? [])
    .slice(0, 3);
  return (
    <>
      <span hidden data-wb-menu />
      {one && (
        <>
          <Item onSelect={actions.edit}>
            <DesktopIcon name="Pencil" size={14} />
            Edit
            <Shortcut>↵</Shortcut>
          </Item>
          {mine.map((chat) => (
            <Item
              key={chat.id}
              onSelect={() => actions.openChat(chat.id, chat.title)}
            >
              <DesktopIcon name="MessageSquare" size={14} />
              Open “{chat.title}”
            </Item>
          ))}
          <Separator />
        </>
      )}
      {group && (
        <>
          <Item onSelect={group.rename}>
            <DesktopIcon name="Pencil" size={14} />
            Rename group
          </Item>
          <Item onSelect={group.ungroup}>
            <DesktopIcon name="Ungroup" size={14} />
            Ungroup
          </Item>
        </>
      )}
      {full && (
        <>
          <Item onSelect={actions.tags}>
            <DesktopIcon name="Tag" size={14} />
            Tags…
            <Shortcut>T</Shortcut>
          </Item>
          <Item onSelect={actions.color}>
            <DesktopIcon name="Palette" size={14} />
            Color…
          </Item>
        </>
      )}
      {(full || group) && <Separator />}
      {full && (
        <Item onSelect={actions.share}>
          <DesktopIcon name="MessageSquarePlus" size={14} />
          {one ? "Add to chat" : `Add ${ids.length} notes to chat`}
          <Shortcut>{chord("L")}</Shortcut>
        </Item>
      )}
      {/* One note at a time makes linked work. */}
      {one && (
        <>
          <Item onSelect={actions.createTicket}>
            <DesktopIcon name="SquarePen" size={14} />
            Create ticket…
          </Item>
          <Item onSelect={actions.createDocument}>
            <DesktopIcon name="FilePlus2" size={14} />
            Create Document…
          </Item>
        </>
      )}
      <Item onSelect={actions.move}>
        <DesktopIcon name="ArrowRight" size={14} />
        Move to board…
      </Item>
      <Item onSelect={actions.duplicate}>
        <DesktopIcon name="CopyPlus" size={14} />
        Duplicate
        <Shortcut>{chord("D")}</Shortcut>
      </Item>
      {one && (
        <>
          <Separator />
          <Item onSelect={actions.copyLink}>
            <DesktopIcon name="Link2" size={14} />
            Copy link
          </Item>
          <Item onSelect={actions.copyMarkdown}>
            <DesktopIcon name="FileText" size={14} />
            Copy as Markdown
          </Item>
        </>
      )}
      <TrashRows
        onTrash={actions.trash}
        shortcut="⌫"
        {...(!one && { label: `Move ${actions.count} notes to Trash` })}
      />
    </>
  );
}

/** A right-click on the canvas itself. */
export function CanvasMenuRows({
  onNew,
  onPaste,
  onSelectAll,
  onZoomIn,
  onZoomOut,
  onActualSize,
  onFit,
}: {
  onNew: () => void;
  onPaste: () => void;
  onSelectAll: () => void;
  onZoomIn: () => void;
  onZoomOut: () => void;
  onActualSize: () => void;
  onFit: () => void;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  return (
    <>
      <span hidden data-wb-menu />
      <Item onSelect={onNew}>
        <DesktopIcon name="Note" size={14} />
        New note
      </Item>
      <Item onSelect={onPaste}>
        <DesktopIcon name="Clipboard" size={14} />
        Paste as note
        <Shortcut>{chord("V")}</Shortcut>
      </Item>
      <Item onSelect={onSelectAll}>
        <DesktopIcon name="SquareMousePointer" size={14} />
        Select all
        <Shortcut>{chord("A")}</Shortcut>
      </Item>
      <Separator />
      <Item onSelect={onZoomIn}>
        <DesktopIcon name="Plus" size={14} />
        Zoom in
        <Shortcut>+</Shortcut>
      </Item>
      <Item onSelect={onZoomOut}>
        <DesktopIcon name="Minus" size={14} />
        Zoom out
        <Shortcut>−</Shortcut>
      </Item>
      <Item onSelect={onActualSize}>
        <DesktopIcon name="Maximize" size={14} />
        Zoom to 100%
      </Item>
      <Item onSelect={onFit}>
        <DesktopIcon name="Maximize" size={14} />
        Fit to view
        <Shortcut>0</Shortcut>
      </Item>
    </>
  );
}
