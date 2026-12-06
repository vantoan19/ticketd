import type { ReactNode } from "react";
import {
  Archive,
  ArchiveRestore,
  ArrowUpRight,
  FileText,
  MessageCircle,
  Network,
  Pencil,
} from "lucide-react";
import { useMenuParts } from "@/components/ui/menu-parts";

/**
 * What a Plan's menu can do. A row shows only when its handler is given: the
 * Plan header has no Open, and a card has no inline Rename.
 */
export type PlanActions = {
  onOpen?: () => void;
  onOpenGraph?: () => void;
  /** Rows the surface adds to the first group, such as "Filter and display…". */
  extra?: ReactNode;
  rename?: {
    run: () => void;
    disabled?: boolean;
    /** Inline in the header (a key, no dots); a dialog on a card ("Rename…"). */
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
  const first = actions.onOpen || actions.onOpenGraph || actions.extra;
  const second = actions.rename || actions.linkDocument || actions.startChat;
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
      {actions.extra}
      {first && second && <Separator />}
      {actions.rename && (
        <Item
          disabled={actions.rename.disabled ?? false}
          onSelect={actions.rename.run}
        >
          <Pencil aria-hidden />
          {actions.rename.inline ? "Rename" : "Rename…"}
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
          <FileText aria-hidden />
          Link a Document…
        </Item>
      )}
      {actions.startChat && (
        <Item
          disabled={actions.startChat.disabled ?? false}
          onSelect={actions.startChat.run}
        >
          <MessageCircle aria-hidden />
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
            <ArchiveRestore aria-hidden />
          ) : (
            <Archive aria-hidden />
          )}
          {actions.archive.archived ? "Reactivate" : "Archive Plan"}
        </Item>
      )}
    </>
  );
}
