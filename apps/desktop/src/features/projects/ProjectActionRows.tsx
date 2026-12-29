import type { ReactNode } from "react";
import {
  Archive,
  ArchiveRestore,
  ArrowUpRight,
  Copy,
  FileText,
  FolderOpen,
  FolderPlus,
  MessageSquarePlus,
  Pencil,
  SquarePen,
  Workflow,
} from "@/lib/icons";
import { menuGroupSeparators, useMenuParts } from "@/components/ui/menu-parts";
import { fileManagerName } from "@/lib/platform";

/**
 * What a Project's menu can do. A row shows only when its handler is given.
 * `open.key` is set only where ↵ on the focused record opens it too (a
 * sidebar item does; a Projects page row's ↵ expands its checkouts).
 */
export type ProjectActions = {
  open?: { run: () => void; key?: boolean };
  /** `reason` makes the row unavailable and says why. */
  showInFinder?: { run: () => void; reason?: string };
  /** Opens New ticket with this Project chosen. `reason` makes it unavailable. */
  newTicket?: { run: () => void; reason?: string };
  /** Starts a New Chat for this Project. */
  newChat?: () => void;
  edit?: () => void;
  /** Rows the surface adds after Edit project…, such as "Register checkout…". */
  extra?: ReactNode;
  /** "Project instructions…": opens Settings › Instructions on this Project. */
  instructions?: () => void;
  /** "Workflow…": the page that shapes this Project's statuses. */
  workflow?: () => void;
  copyId?: () => void;
  archive?: { archived: boolean; run: () => void };
};

/**
 * A Project's actions, written once for the ⋯ menu and the right-click menu.
 * Groups: Open · Create · Change and copy · Danger. Reactivate is plain, not red.
 */
export function ProjectActionRows({ actions }: { actions: ProjectActions }) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const sep = menuGroupSeparators([
    [actions.open, actions.showInFinder].filter(Boolean).length,
    [actions.newTicket, actions.newChat].filter(Boolean).length,
    [
      actions.edit,
      actions.extra,
      actions.instructions,
      actions.workflow,
      actions.copyId,
    ].filter(Boolean).length,
    actions.archive ? 1 : 0,
  ]);
  return (
    <>
      {actions.open && (
        <Item onSelect={actions.open.run}>
          <ArrowUpRight aria-hidden />
          Open
          {actions.open.key && <Shortcut>↵</Shortcut>}
        </Item>
      )}
      {actions.showInFinder && (
        <Item
          disabled={Boolean(actions.showInFinder.reason)}
          {...(actions.showInFinder.reason && {
            reason: actions.showInFinder.reason,
          })}
          onSelect={actions.showInFinder.run}
        >
          <FolderOpen aria-hidden />
          Show in {fileManagerName()}
        </Item>
      )}
      {sep[1] && <Separator />}
      {actions.newTicket && (
        <Item
          disabled={Boolean(actions.newTicket.reason)}
          {...(actions.newTicket.reason && {
            reason: actions.newTicket.reason,
          })}
          onSelect={actions.newTicket.run}
        >
          <SquarePen aria-hidden />
          New ticket
        </Item>
      )}
      {actions.newChat && (
        <Item onSelect={actions.newChat}>
          <MessageSquarePlus aria-hidden />
          New Chat
        </Item>
      )}
      {sep[2] && <Separator />}
      {actions.edit && (
        <Item onSelect={actions.edit}>
          <Pencil aria-hidden />
          Edit project…
        </Item>
      )}
      {actions.extra}
      {actions.instructions && (
        <Item onSelect={actions.instructions}>
          <FileText aria-hidden />
          Project instructions…
        </Item>
      )}
      {actions.workflow && (
        <Item onSelect={actions.workflow}>
          <Workflow aria-hidden />
          Workflow…
        </Item>
      )}
      {actions.copyId && (
        <Item onSelect={actions.copyId}>
          <Copy aria-hidden />
          Copy project ID
        </Item>
      )}
      {sep[3] && <Separator />}
      {actions.archive && (
        <Item
          variant={actions.archive.archived ? "default" : "destructive"}
          onSelect={actions.archive.run}
        >
          {actions.archive.archived ? (
            <ArchiveRestore aria-hidden />
          ) : (
            <Archive aria-hidden />
          )}
          {actions.archive.archived ? "Reactivate" : "Archive project"}
        </Item>
      )}
    </>
  );
}

/** "Register checkout…": the Projects page's own row in the Change group. */
export function ProjectRegisterCheckoutRow({
  onSelect,
}: {
  onSelect: () => void;
}) {
  const { Item } = useMenuParts();
  return (
    <Item onSelect={onSelect}>
      <FolderPlus aria-hidden />
      Register checkout…
    </Item>
  );
}
