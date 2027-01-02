import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";

/**
 * What a Plan's menu can do. A row shows only when its handler is given: the
 * Plan header has no Open, and a card has no inline Rename.
 */
export type PlanActions = {
  todayId?: string;
  onOpen?: () => void;
  onOpenGraph?: () => void;
  /** Rows the surface adds to the first group, such as "Filter and display…". */
  extra?: ReactNode;
  /** Opens "How you review"; given only where there is something to choose. */
  review?: () => void;
  rename?: {
    run: () => void;
    disabled?: boolean;
    /** Inline in the header (a key shown); a dialog on a card. Both read "Rename". */
    inline?: { shortcut: string };
  };
  linkDocument?: { run: () => void; disabled?: boolean };
  startChat?: { run: () => void; disabled?: boolean };
  archive?: { archived: boolean; run: () => void; disabled?: boolean };
};

/**
 * A Plan's actions, written once for the ⋯ menu and the right-click menu.
 * Groups: Open · Change · Danger. Reactivate is not a danger, so it is plain.
 */
export function PlanActionRows({ actions }: { actions: PlanActions }) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const first =
    actions.onOpen || actions.onOpenGraph || actions.extra || actions.review;
  const second = actions.rename || actions.linkDocument || actions.startChat;
  return (
    <>
      {actions.todayId && <TodayMenuItem kind="plan" id={actions.todayId} />}
      {actions.onOpen && (
        <Item onSelect={actions.onOpen}>
          <DesktopIcon name="ArrowUpRight" size={14} />
          Open
          <Shortcut>↵</Shortcut>
        </Item>
      )}
      {actions.onOpenGraph && (
        <Item onSelect={actions.onOpenGraph}>
          <DesktopIcon name="Network" size={14} />
          Open in graph
        </Item>
      )}
      {actions.extra}
      {actions.review && (
        <Item onSelect={actions.review}>
          <DesktopIcon name="Check" size={14} />
          How you review…
        </Item>
      )}
      {first && second && <Separator />}
      {actions.rename && (
        <Item
          disabled={actions.rename.disabled ?? false}
          onSelect={actions.rename.run}
        >
          <DesktopIcon name="Pencil" size={14} />
          Rename
          {actions.rename.inline && (
            <Shortcut>{actions.rename.inline.shortcut}</Shortcut>
          )}
        </Item>
      )}
      {actions.linkDocument && (
        <Item
          disabled={actions.linkDocument.disabled ?? false}
          onSelect={actions.linkDocument.run}
        >
          <DesktopIcon name="FileText" size={14} />
          Link a Document…
        </Item>
      )}
      {actions.startChat && (
        <Item
          disabled={actions.startChat.disabled ?? false}
          onSelect={actions.startChat.run}
        >
          <DesktopIcon name="MessageCircle" size={14} />
          Start chat
        </Item>
      )}
      {(first || second) && actions.archive && <Separator />}
      {actions.archive && (
        <Item
          variant={actions.archive.archived ? "default" : "destructive"}
          disabled={actions.archive.disabled ?? false}
          onSelect={actions.archive.run}
        >
          {actions.archive.archived ? (
            <DesktopIcon name="ArchiveArrowUp" size={14} />
          ) : (
            <DesktopIcon name="Archive" size={14} />
          )}
          {actions.archive.archived ? "Reactivate" : "Archive Plan"}
        </Item>
      )}
    </>
  );
}
