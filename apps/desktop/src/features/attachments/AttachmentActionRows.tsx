import {
  CloudDownload,
  Download,
  Eye,
  Link,
  Pencil,
  RefreshCw,
  RotateCcw,
  Trash2,
  Unlink,
} from "lucide-react";
import type { Attachment } from "@/lib/api/attachments";
import { libraryFileActions } from "./library-file-actions";
import { useMenuParts } from "@/components/ui/menu-parts";

/**
 * What a file's menu can do. A row shows only when its handler is given: a
 * file in the library has no ticket to detach from, a ticket's card has nothing
 * to restore.
 */
export type AttachmentActions = {
  onOpen?: () => void;
  rename?: () => void;
  replace?: () => void;
  download?: () => void;
  restore?: () => void;
  copyLink?: () => void;
  /** `reason` makes the row unavailable and says why. */
  exportFile?: { run: () => void; reason?: string | null; busy?: boolean };
  detach?: { run: () => void; disabled?: boolean };
  removeRemote?: () => void;
  /** Opens the confirmation; nothing is deleted until it is confirmed. */
  purge?: { run: () => void; pending: boolean };
};

/**
 * A file's actions, written once for the ⋯ menu and the right-click menu.
 * Groups: Open · Change · Copy · Danger. Delete permanently only opens its
 * confirmation; Detach acts at once with Undo.
 */
export function AttachmentActionRows({
  actions,
}: {
  actions: AttachmentActions;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const change =
    actions.rename || actions.replace || actions.restore || actions.download;
  const copy = actions.copyLink || actions.exportFile;
  const danger = actions.detach || actions.removeRemote || actions.purge;
  // A short menu (Open, Rename…, Restore) reads as one group.
  const openApart = Boolean(actions.replace || copy);
  return (
    <>
      {actions.onOpen && (
        <Item onSelect={actions.onOpen}>
          <Eye aria-hidden />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {actions.onOpen && change && openApart && <Separator />}
      {actions.rename && (
        <Item onSelect={actions.rename}>
          <Pencil aria-hidden />
          Rename…
        </Item>
      )}
      {actions.replace && (
        <Item onSelect={actions.replace}>
          <RefreshCw aria-hidden />
          Replace…
        </Item>
      )}
      {actions.download && (
        <Item onSelect={actions.download}>
          <CloudDownload aria-hidden />
          Download
        </Item>
      )}
      {actions.restore && (
        <Item onSelect={actions.restore}>
          <RotateCcw aria-hidden />
          Restore
        </Item>
      )}
      {(actions.onOpen || change) && copy && <Separator />}
      {actions.copyLink && (
        <Item onSelect={actions.copyLink}>
          <Link aria-hidden />
          Copy link
        </Item>
      )}
      {actions.exportFile && (
        <Item
          disabled={Boolean(
            actions.exportFile.busy || actions.exportFile.reason,
          )}
          {...(actions.exportFile.reason && {
            reason: actions.exportFile.reason,
          })}
          onSelect={actions.exportFile.run}
        >
          <Download aria-hidden />
          Export file
        </Item>
      )}
      {(actions.onOpen || change || copy) && danger && <Separator />}
      {actions.detach && (
        <Item
          variant="destructive"
          disabled={actions.detach.disabled ?? false}
          onSelect={actions.detach.run}
        >
          <Unlink aria-hidden />
          Detach from ticket
        </Item>
      )}
      {actions.removeRemote && (
        <Item variant="destructive" onSelect={actions.removeRemote}>
          <Unlink aria-hidden />
          Remove from ticketd…
        </Item>
      )}
      {actions.purge && (
        <Item variant="destructive" onSelect={actions.purge.run}>
          <Trash2 aria-hidden />
          {actions.purge.pending ? "Finish deleting…" : "Delete permanently…"}
        </Item>
      )}
    </>
  );
}

/** The library's destructive rows in the preview's "…", where Export, Copy link, Restore and Download are the header's own. */
export function PreviewFileActions({
  file,
  onRemoveRemote,
  onPurge,
}: {
  file: Attachment;
  onRemoveRemote: () => void;
  onPurge: () => void;
}) {
  const none = () => undefined;
  const actions = libraryFileActions(file, true, {
    state: undefined,
    download: none,
    restore: none,
    copyLink: none,
    exportFile: none,
    remove: onRemoveRemote,
    purge: onPurge,
  });
  return Object.keys(actions).length ? (
    <AttachmentActionRows actions={actions} />
  ) : null;
}
