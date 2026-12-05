import type { ReactNode } from "react";
import {
  Archive,
  ArchiveRestore,
  ArrowUpRight,
  Copy,
  FolderOpen,
  FolderPlus,
  Pencil,
} from "lucide-react";
import { useMenuParts } from "@/components/ui/menu-parts";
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
  edit?: () => void;
  /** Rows the surface adds to the Change group, such as "Register checkout…". */
  extra?: ReactNode;
  copyId?: () => void;
  archive?: { archived: boolean; run: () => void };
};

/**
 * A Project's actions, written once for the ⋯ menu and the right-click menu.
 * Groups: Open · Change · Copy · Danger. Reactivate is plain, not red.
 */
export function ProjectActionRows({ actions }: { actions: ProjectActions }) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const first = actions.open || actions.showInFinder;
  const change = actions.edit || actions.extra;
  const groups = [first, change, actions.copyId, actions.archive];
  const between = (index: number) =>
    groups.slice(0, index).some(Boolean) && groups[index] ? (
      <Separator />
    ) : null;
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
      {between(1)}
      {actions.edit && (
        <Item onSelect={actions.edit}>
          <Pencil aria-hidden />
          Edit project…
        </Item>
      )}
      {actions.extra}
      {between(2)}
      {actions.copyId && (
        <Item onSelect={actions.copyId}>
          <Copy aria-hidden />
          Copy project ID
        </Item>
      )}
      {between(3)}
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
