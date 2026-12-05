import type { ReactElement } from "react";
import {
  ArrowUpRight,
  Columns2,
  Copy,
  ExternalLink,
  Link2,
} from "lucide-react";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useStatusLine } from "@/components/ui/use-status-line";
import { writeClipboard } from "@/lib/clipboard";

/** Copies `text` and says so on the pane's status line, or why it could not. */
export function useCopy() {
  const statusLine = useStatusLine();
  return (label: string, text: string) =>
    void writeClipboard(text).then((failure) =>
      statusLine.show(
        failure === null
          ? { message: `Copied ${label}` }
          : { message: `Couldn't copy ${label}: ${failure}.`, tone: "error" },
      ),
    );
}

/**
 * The right-click menu of a record named in running text (a RecordLink or a
 * T-XXXX chip): Open, Open beside where the surface has a place beside, then
 * Copy reference and Copy Markdown link. `markdown` is the link as it is
 * written in a description, `ticketd://ticket/T-KQ12`.
 */
export function RecordChipMenu({
  children,
  label,
  reference,
  markdown,
  onOpen,
  onOpenBeside,
}: {
  /** The chip: it must accept a ref and DOM handlers. */
  children: ReactElement;
  label: string;
  reference?: string;
  markdown: string;
  onOpen: () => void;
  onOpenBeside?: (() => void) | null | undefined;
}) {
  const copy = useCopy();
  return (
    <ContextMenuTarget
      label={label}
      ring="chip"
      menu={() => (
        <>
          <ContextMenuItem onSelect={onOpen}>
            <ArrowUpRight aria-hidden />
            Open
            <ContextMenuShortcut>↵</ContextMenuShortcut>
          </ContextMenuItem>
          {onOpenBeside && (
            <ContextMenuItem onSelect={onOpenBeside}>
              <Columns2 aria-hidden />
              Open beside
            </ContextMenuItem>
          )}
          <ContextMenuSeparator />
          {reference && (
            <ContextMenuItem onSelect={() => copy("reference", reference)}>
              <Copy aria-hidden />
              Copy reference
            </ContextMenuItem>
          )}
          <ContextMenuItem onSelect={() => copy("Markdown link", markdown)}>
            <Link2 aria-hidden />
            Copy Markdown link
          </ContextMenuItem>
        </>
      )}
    >
      {children}
    </ContextMenuTarget>
  );
}

/** The right-click menu of a link to a web page in prose: Open link, Copy link address. */
export function ExternalLinkMenu({
  children,
  href,
  onOpen,
}: {
  children: ReactElement;
  href: string;
  onOpen: () => void;
}) {
  const copy = useCopy();
  return (
    <ContextMenuTarget
      label="Link actions"
      ring="chip"
      menu={() => (
        <>
          <ContextMenuItem onSelect={onOpen}>
            <ExternalLink aria-hidden />
            Open link
            <ContextMenuShortcut>↵</ContextMenuShortcut>
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem onSelect={() => copy("link address", href)}>
            <Link2 aria-hidden />
            Copy link address
          </ContextMenuItem>
        </>
      )}
    >
      {children}
    </ContextMenuTarget>
  );
}
