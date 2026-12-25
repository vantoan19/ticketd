import type { ReactElement } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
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
            <DesktopIcon name="ArrowUpRight" size={14} />
            Open
            <ContextMenuShortcut>↵</ContextMenuShortcut>
          </ContextMenuItem>
          {onOpenBeside && (
            <ContextMenuItem onSelect={onOpenBeside}>
              <DesktopIcon name="Columns2" size={14} />
              Open beside
            </ContextMenuItem>
          )}
          <ContextMenuSeparator />
          {reference && (
            <ContextMenuItem onSelect={() => copy("reference", reference)}>
              <DesktopIcon name="Copy" size={14} />
              Copy reference
            </ContextMenuItem>
          )}
          <ContextMenuItem onSelect={() => copy("Markdown link", markdown)}>
            <DesktopIcon name="Link2" size={14} />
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
                <DesktopIcon name="Globe" size={14} />
                Open in ticketd
              </ContextMenuItem>
              {externalAction && (
                <ContextMenuItem onSelect={externalAction}>
                  <DesktopIcon name="ArrowUpRight" size={14} />
                  Open in your browser
                </ContextMenuItem>
              )}
              <ContextMenuSeparator />
            </>
          ) : (
            externalAction && (
              <ContextMenuItem onSelect={externalAction}>
                <DesktopIcon name="ExternalLink" size={14} />
                Open link
                <ContextMenuShortcut>↵</ContextMenuShortcut>
              </ContextMenuItem>
            )
          )}
          <ContextMenuItem onSelect={() => copy("link address", href)}>
            <DesktopIcon name="Link2" size={14} />
            Copy link address
          </ContextMenuItem>
        </>
      )}
    >
      {children}
    </ContextMenuTarget>
  );
}
