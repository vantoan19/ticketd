import { chord } from "./chord";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";

/* The rows of the menus on boards and notes, for a ⋯ or a right-click menu. */

/** A board's card. Scratchpad is permanent: no rename. */
export function CardMenuRows({
  onOpen,
  onRename,
  onCopy,
  onTrash,
}: {
  onOpen: () => void;
  onRename?: (() => void) | undefined;
  onCopy: () => void;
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
  onRename,
  onSelectAll,
  onCopy,
  onTrash,
}: {
  onRename?: (() => void) | undefined;
  onSelectAll: () => void;
  onCopy: () => void;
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
  duplicate: () => void;
  copyLink: () => void;
  copyMarkdown: () => void;
};

/**
 * A note's menu, or a selection's. The bar's ⋯ leaves out what the bar already
 * offers (`full` is the right-click menu).
 */
export function NoteMenuRows({
  one,
  full,
  actions,
}: {
  one: boolean;
  full: boolean;
  actions: NoteActions;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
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
          <Separator />
        </>
      )}
      {full && (
        <>
          <Item onSelect={actions.color}>
            <DesktopIcon name="Palette" size={14} />
            Color…
          </Item>
          <Separator />
        </>
      )}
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
