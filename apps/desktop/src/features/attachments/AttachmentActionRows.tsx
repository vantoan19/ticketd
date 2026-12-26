import { DesktopIcon } from "@/components/ui/desktop-icon";
import { menuGroupSeparators, useMenuParts } from "@/components/ui/menu-parts";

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
  saveAsArtifact?: (() => void) | undefined;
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
  const openCount = actions.onOpen ? 1 : 0;
  const changeCount = [
    actions.rename,
    actions.replace,
    actions.download,
    actions.restore,
  ].filter(Boolean).length;
  const copyCount = [
    actions.copyLink,
    actions.exportFile,
    actions.saveAsArtifact,
  ].filter(Boolean).length;
  const dangerCount = [
    actions.detach,
    actions.removeRemote,
    actions.purge,
  ].filter(Boolean).length;
  // A short menu (Open, Rename…, Restore) reads as one group.
  const openApart = Boolean(actions.replace || copyCount > 0);
  const sep = openApart
    ? menuGroupSeparators([openCount, changeCount, copyCount, dangerCount])
    : [
        false,
        false,
        ...menuGroupSeparators([
          openCount + changeCount,
          copyCount,
          dangerCount,
        ]).slice(1),
      ];
  return (
    <>
      {actions.onOpen && (
        <Item onSelect={actions.onOpen}>
          <DesktopIcon name="Eye" />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {sep[1] && <Separator />}
      {actions.rename && (
        <Item onSelect={actions.rename}>
          <DesktopIcon name="Pencil" />
          Rename…
        </Item>
      )}
      {actions.replace && (
        <Item onSelect={actions.replace}>
          <DesktopIcon name="RefreshCw" />
          Replace…
        </Item>
      )}
      {actions.download && (
        <Item onSelect={actions.download}>
          <DesktopIcon name="CloudDownload" />
          Download
        </Item>
      )}
      {actions.restore && (
        <Item onSelect={actions.restore}>
          <DesktopIcon name="RotateCcw" />
          Restore
        </Item>
      )}
      {sep[2] && <Separator />}
      {actions.saveAsArtifact && (
        <Item onSelect={actions.saveAsArtifact}>
          <DesktopIcon name="Box" />
          Save as Artifact…
        </Item>
      )}
      {actions.copyLink && (
        <Item onSelect={actions.copyLink}>
          <DesktopIcon name="Link2" />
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
          <DesktopIcon name="Download" />
          Export file
        </Item>
      )}
      {sep[3] && <Separator />}
      {actions.detach && (
        <Item
          variant="destructive"
          disabled={actions.detach.disabled ?? false}
          onSelect={actions.detach.run}
        >
          <DesktopIcon name="Unlink" />
          Detach from ticket
        </Item>
      )}
      {actions.removeRemote && (
        <Item variant="destructive" onSelect={actions.removeRemote}>
          <DesktopIcon name="Unlink" />
          Remove from ticketd…
        </Item>
      )}
      {actions.purge && (
        <Item variant="destructive" onSelect={actions.purge.run}>
          <DesktopIcon name="Trash2" />
          {actions.purge.pending ? "Finish deleting…" : "Delete permanently…"}
        </Item>
      )}
    </>
  );
}
