import type { ReactElement } from "react";
import {
  ArrowUpRight,
  Columns2,
  Copy,
  ExternalLink,
  Globe,
  Link2,
} from "lucide-react";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useCopyText } from "@/components/ui/use-copy-text";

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
  const copy = useCopyText();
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

/**
 * The right-click menu of a link to a web page in prose. Inside a main object
 * on platforms with embedded Browser support (`onOpenInApp` provided), offers
 * Open in ticketd and Open in your browser before Copy link address; otherwise
 * offers Open link and Copy link address.
 */
export function ExternalLinkMenu({
  children,
  href,
  onOpen,
  onOpenInApp,
  onOpenExternal,
}: {
  children: ReactElement;
  href: string;
  onOpen?: (() => void) | undefined;
  onOpenInApp?: (() => void) | undefined;
  onOpenExternal?: (() => void) | undefined;
}) {
  const copy = useCopyText();
  const externalAction = onOpenExternal ?? onOpen;
  return (
    <ContextMenuTarget
      label="Link actions"
      ring="chip"
      menu={() => (
        <>
          {onOpenInApp ? (
            <>
              <ContextMenuItem onSelect={onOpenInApp}>
                <Globe aria-hidden />
                Open in ticketd
              </ContextMenuItem>
              {externalAction && (
                <ContextMenuItem onSelect={externalAction}>
                  <ArrowUpRight aria-hidden />
                  Open in your browser
                </ContextMenuItem>
              )}
              <ContextMenuSeparator />
            </>
          ) : (
            externalAction && (
              <ContextMenuItem onSelect={externalAction}>
                <ExternalLink aria-hidden />
                Open link
                <ContextMenuShortcut>↵</ContextMenuShortcut>
              </ContextMenuItem>
            )
          )}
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
