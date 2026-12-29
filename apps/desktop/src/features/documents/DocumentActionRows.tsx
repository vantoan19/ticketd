import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { menuGroupSeparators, useMenuParts } from "@/components/ui/menu-parts";
import { shortcutLabel } from "@/lib/shortcuts";

/**
 * What a Document's menu can do. A row shows only when its handler is given:
 * the list row has no use for a reader-only action and the reader no use for
 * Open, so one set of rows serves the ⋯ menu and the right-click menu.
 */
export type DocumentActions = {
  todayId?: string;
  onOpen?: () => void;
  onOpenGraph?: () => void;
  onHistory?: () => void;
  /** Absent while the pin state is unknown or the Document is in Trash. */
  pin?: { pinned: boolean; toggle: () => void };
  onCreateTicket?: () => void;
  createTicketDisabled?: boolean;
  onCopyLink?: () => void;
  onExport?: () => void;
  exportBusy?: boolean;
  trash?: { trashed: boolean; toggle: () => void };
};

/**
 * A Document's actions, written once for both menu kinds. Groups: Open ·
 * Change · Act · Copy · Danger. `P` is shown only because it pins the focused
 * Document in the list.
 */
export function DocumentActionRows({ actions }: { actions: DocumentActions }) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const sep = menuGroupSeparators([
    [actions.onOpen, actions.onOpenGraph, actions.onHistory].filter(Boolean)
      .length,
    [actions.pin, actions.onCreateTicket].filter(Boolean).length,
    [actions.onCopyLink, actions.onExport].filter(Boolean).length,
    actions.trash ? 1 : 0,
  ]);
  return (
    <>
      {actions.onOpen && (
        <Item onSelect={actions.onOpen}>
          <DesktopIcon name="ArrowUpRight" />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {actions.onOpenGraph && (
        <Item onSelect={actions.onOpenGraph}>
          <DesktopIcon name="Network" />
          Open in graph
        </Item>
      )}
      {actions.onHistory && (
        <Item onSelect={actions.onHistory}>
          <DesktopIcon name="History" />
          History…
        </Item>
      )}
      {sep[1] && <Separator />}
      {actions.pin && (
        <Item onSelect={actions.pin.toggle}>
          {actions.pin.pinned ? (
            <DesktopIcon name="PinOff" />
          ) : (
            <DesktopIcon name="Pin" />
          )}
          {actions.pin.pinned ? "Unpin Document" : "Pin Document"}
          <Shortcut>{shortcutLabel("documents-pin")}</Shortcut>
        </Item>
      )}
      {actions.onCreateTicket && (
        <Item
          disabled={actions.createTicketDisabled ?? false}
          onSelect={actions.onCreateTicket}
        >
          <DesktopIcon name="SquarePen" />
          Create ticket from this
        </Item>
      )}
      {sep[2] && <Separator />}
      {actions.todayId && !actions.trash?.trashed && (
        <TodayMenuItem kind="document" id={actions.todayId} />
      )}
      {actions.onCopyLink && (
        <Item onSelect={actions.onCopyLink}>
          <DesktopIcon name="Link2" />
          Copy Markdown link
        </Item>
      )}
      {actions.onExport && (
        <Item
          disabled={actions.exportBusy ?? false}
          onSelect={actions.onExport}
        >
          <DesktopIcon name="Download" />
          Export Markdown with files…
        </Item>
      )}
      {sep[3] && <Separator />}
      {actions.trash && (
        <Item
          variant={actions.trash.trashed ? "default" : "destructive"}
          onSelect={actions.trash.toggle}
        >
          {actions.trash.trashed ? (
            <DesktopIcon name="Undo2" />
          ) : (
            <DesktopIcon name="Trash2" />
          )}
          {actions.trash.trashed ? "Restore" : "Move to Trash"}
        </Item>
      )}
    </>
  );
}
