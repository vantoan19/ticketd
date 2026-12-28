import * as React from "react";
import { cn } from "cn";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Dialog as DialogPrimitive } from "radix-ui";

import { Button } from "@/components/ui/button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { useClosingOverlayRef } from "@/components/ui/use-closing-overlay-ref";
import { useFocusReturn } from "@/components/ui/use-focus-return";
import {
  focusableRecordTarget,
  openRecordTarget,
} from "@/lib/context-menu-policy";
import { spring } from "@/lib/motion-tokens";
import "./dialog.css";

// The opener, which focus returns to when the dialog closes.
const DialogInvocation = React.createContext<HTMLElement | null>(null);

function captureInvocation(): HTMLElement | null {
  let element =
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
  const menu = element?.closest("[role=menu]");
  if (menu) {
    const trigger = menu.id
      ? [...document.querySelectorAll<HTMLElement>("[aria-controls]")].find(
          (candidate) =>
            candidate.getAttribute("aria-controls") === menu.id &&
            !candidate.closest("[role=menu]"),
        )
      : undefined;
    element = trigger ?? focusableRecordTarget(openRecordTarget()) ?? element;
  }
  return element;
}

function Dialog({
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Root>) {
  const [invocation, setInvocation] = React.useState(() => ({
    open: Boolean(props.open),
    origin: props.open ? captureInvocation() : null,
  }));
  if (Boolean(props.open) !== invocation.open) {
    setInvocation({
      open: Boolean(props.open),
      origin: props.open ? captureInvocation() : invocation.origin,
    });
  }
  return (
    <DialogInvocation value={invocation.origin}>
      <DialogPrimitive.Root data-slot="dialog" {...props} />
    </DialogInvocation>
  );
}

function DialogTrigger({
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Trigger>) {
  return <DialogPrimitive.Trigger data-slot="dialog-trigger" {...props} />;
}

function DialogPortal({
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Portal>) {
  return <DialogPrimitive.Portal data-slot="dialog-portal" {...props} />;
}

function DialogClose({
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Close>) {
  return <DialogPrimitive.Close data-slot="dialog-close" {...props} />;
}

/** How many dialogs cover the page; `body[data-dialog-open]` while any does. */
let openOverlays = 0;
function markBodyCovered() {
  openOverlays += 1;
  document.body.dataset.dialogOpen = "";
  return () => {
    openOverlays -= 1;
    if (openOverlays === 0) delete document.body.dataset.dialogOpen;
  };
}

function DialogOverlay({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Overlay>) {
  React.useLayoutEffect(markBodyCovered, []);
  return (
    <DialogPrimitive.Overlay
      data-slot="dialog-overlay"
      className={cn("ui-overlay fixed inset-0 z-50", className)}
      {...props}
    />
  );
}

/**
 * True while the dialog's size changes because `expanded` did, and for the
 * spring that follows. The size transition (styles.css) is declared only for
 * that moment, so resizing the window never animates the dialog.
 */
function useResizing(expanded: boolean): boolean {
  const [seen, setSeen] = React.useState(expanded);
  const [resizing, setResizing] = React.useState(false);
  // Set while rendering, so the first frame of the change already carries it.
  if (seen !== expanded) {
    setSeen(expanded);
    setResizing(true);
  }
  React.useEffect(() => {
    if (!resizing) return;
    const finish = () => setResizing(false);
    const done = setTimeout(finish, spring("smooth").duration * 1000);
    window.addEventListener("resize", finish);
    return () => {
      clearTimeout(done);
      window.removeEventListener("resize", finish);
    };
  }, [resizing, seen]);
  return resizing;
}

function DialogContent({
  ref,
  className,
  children,
  showCloseButton = true,
  overlay = true,
  surface = "default",
  expanded = false,
  variant = "default",
  size,
  returnFocus,
  resolveReturnFocus,
  onOpenAutoFocus,
  onCloseAutoFocus,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Content> & {
  overlay?: boolean;
  surface?: "default" | "centered" | "create" | "capture" | "modal-capture";
  expanded?: boolean;
  showCloseButton?: boolean;
  /**
   * `flush` drops the padding and gap so the content draws its own
   * full-width header, body and footer bands, as the attachment preview does.
   */
  variant?: "default" | "flush";
  /**
   * DESIGN.md section 11: `sm` 480 (confirm), `md` 640 (form, picker), `lg`
   * 920 (review, compare), all anchored at max(48px, 12vh) so they grow
   * downward and never re-centre; `viewer` (the attachment preview and the
   * expanded diagram) is min(1200px, 100vw − 48) wide and 100dvh − 64 tall,
   * 40px from the top, and 12px from every edge under 880px. Use
   * DialogShell for every dialog but the viewer.
   */
  size?: "sm" | "md" | "lg" | "viewer" | "palette";
  /** Where focus goes on close when the opener no longer exists. */
  returnFocus?: React.RefObject<HTMLElement | null>;
  /** The current logical opener when responsive chrome replaced the original node. */
  resolveReturnFocus?: () => HTMLElement | null;
}) {
  const opener = React.useContext(DialogInvocation);
  const resizing = useResizing(expanded);
  const { focusOpener, ...focus } = useFocusReturn(
    returnFocus,
    {
      ...(onOpenAutoFocus && { onOpenAutoFocus }),
      ...(onCloseAutoFocus && { onCloseAutoFocus }),
    },
    opener,
    resolveReturnFocus,
  );
  const contentRef = useClosingOverlayRef(ref, focusOpener);
  return (
    <DialogPortal data-slot="dialog-portal">
      {overlay && <DialogOverlay data-surface={surface} />}
      <DialogPrimitive.Content
        ref={contentRef}
        data-slot="dialog-content"
        data-size={size ?? "default"}
        data-surface={surface}
        data-expanded={expanded || undefined}
        data-resizing={resizing || undefined}
        className={cn(
          // Position and width come from data-size in styles.css.
          "ui-dialog fixed z-50 grid outline-none",
          variant === "flush" ? "gap-0 overflow-hidden p-0" : "gap-4 p-6",
          className,
        )}
        {...props}
        {...focus}
      >
        {/* Overlays inside a dialog are bounded by the window, not the pane below. */}
        <OverlayBoundary element={null}>{children}</OverlayBoundary>
        {showCloseButton && (
          <DialogPrimitive.Close asChild>
            <Button
              variant="ghost"
              size="icon-sm"
              className="absolute right-3 top-3"
            >
              <DesktopIcon name="X" />
              <span className="sr-only">Close</span>
            </Button>
          </DialogPrimitive.Close>
        )}
      </DialogPrimitive.Content>
    </DialogPortal>
  );
}

function DialogHeader({
  className,
  children,
  showCloseButton = false,
  ...props
}: React.ComponentProps<"div"> & { showCloseButton?: boolean }) {
  return (
    <div
      data-slot="dialog-header"
      className={cn(
        "relative flex flex-col gap-2 text-center sm:text-left",
        className,
      )}
      {...props}
    >
      {children}
      {showCloseButton && (
        <DialogPrimitive.Close asChild>
          <Button
            variant="ghost"
            size="icon-sm"
            className="ui-dialog-header-close absolute -right-3 -top-3"
          >
            <DesktopIcon name="X" />
            <span className="sr-only">Close</span>
          </Button>
        </DialogPrimitive.Close>
      )}
    </div>
  );
}

function DialogFooter({
  className,
  showCloseButton = false,
  children,
  ...props
}: React.ComponentProps<"div"> & {
  showCloseButton?: boolean;
}) {
  return (
    <div
      data-slot="dialog-footer"
      className={cn(
        "flex flex-col-reverse gap-2 sm:flex-row sm:justify-end",
        className,
      )}
      {...props}
    >
      {children}
      {showCloseButton && (
        <DialogPrimitive.Close asChild>
          <Button variant="outline">Close</Button>
        </DialogPrimitive.Close>
      )}
    </div>
  );
}

function DialogTitle({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Title>) {
  return (
    <DialogPrimitive.Title
      data-slot="dialog-title"
      className={cn("ui-section-title", className)}
      {...props}
    />
  );
}

function DialogDescription({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Description>) {
  return (
    <DialogPrimitive.Description
      data-slot="dialog-description"
      className={cn("text-sm text-muted-foreground", className)}
      {...props}
    />
  );
}

export {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogOverlay,
  DialogPortal,
  DialogTitle,
  DialogTrigger,
};
