import {
  ArrowUpRight,
  Download,
  History,
  Link2,
  Network,
  Pin,
  PinOff,
  SquarePen,
  Trash2,
  Undo2,
} from "lucide-react";
import { useMenuParts } from "@/components/ui/menu-parts";
import { shortcutLabel } from "@/lib/shortcuts";

/**
 * What a Document's menu can do. A row shows only when its handler is given:
 * the list row has no use for a reader-only action and the reader no use for
 * Open, so one set of rows serves the ⋯ menu and the right-click menu.
 */
export type DocumentActions = {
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
  const openGroup = actions.onOpen || actions.onOpenGraph || actions.onHistory;
  const actGroup = actions.pin || actions.onCreateTicket;
  const copyGroup = actions.onCopyLink || actions.onExport;
  const groups = [openGroup, actGroup, copyGroup, actions.trash];
  const between = (index: number) =>
    groups.slice(0, index).some(Boolean) && groups[index] ? (
      <Separator />
    ) : null;
  return (
    <>
      {actions.onOpen && (
        <Item onSelect={actions.onOpen}>
          <ArrowUpRight aria-hidden />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {actions.onOpenGraph && (
        <Item onSelect={actions.onOpenGraph}>
          <Network aria-hidden />
          Open in graph
        </Item>
      )}
      {actions.onHistory && (
        <Item onSelect={actions.onHistory}>
          <History aria-hidden />
          History…
        </Item>
      )}
      {between(1)}
      {actions.pin && (
        <Item onSelect={actions.pin.toggle}>
          {actions.pin.pinned ? <PinOff aria-hidden /> : <Pin aria-hidden />}
          {actions.pin.pinned ? "Unpin Document" : "Pin Document"}
          <Shortcut>{shortcutLabel("documents-pin")}</Shortcut>
        </Item>
      )}
      {actions.onCreateTicket && (
        <Item
          disabled={actions.createTicketDisabled ?? false}
          onSelect={actions.onCreateTicket}
        >
          <SquarePen aria-hidden />
          Create ticket from this
        </Item>
      )}
      {between(2)}
      {actions.onCopyLink && (
        <Item onSelect={actions.onCopyLink}>
          <Link2 aria-hidden />
          Copy Markdown link
        </Item>
      )}
      {actions.onExport && (
        <Item
          disabled={actions.exportBusy ?? false}
          onSelect={actions.onExport}
        >
          <Download aria-hidden />
          Export Markdown with files…
        </Item>
      )}
      {between(3)}
      {actions.trash && (
        <Item
          variant={actions.trash.trashed ? "default" : "destructive"}
          onSelect={actions.trash.toggle}
        >
          {actions.trash.trashed ? (
            <Undo2 aria-hidden />
          ) : (
            <Trash2 aria-hidden />
          )}
          {actions.trash.trashed ? "Restore" : "Move to Trash"}
        </Item>
      )}
    </>
  );
}
