import {
  useId,
  useRef,
  type ReactNode,
  type RefObject,
  type KeyboardEventHandler,
} from "react";
import type { LucideIcon } from "lucide-react";
import { FilePlus2 } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { IconButton } from "@/components/ui/icon-button";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
  type ShortcutId,
} from "@/lib/shortcuts";

/**
 * The one dialog (DESIGN.md section 11, P5). Anchored at max(48px, 12vh) and
 * growing downward, so typing, searching or a result never re-centres it.
 *
 * - Header: a 16/24 title naming the action and its target (a confirm asks a
 *   question: "Move T-FV10 to Trash?"), one optional sentence, the close X.
 * - Body (`children`): 16px inset, scrolls inside; header and footer stay put.
 * - `error`: the failure. The dialog stays open and shows it as a compact
 *   error Alert above the footer; clear it when the person retries.
 * - Footer: a transparent Edge-to-Edge Hairline band (`--group-hairline`).
 *   `footerLeading` holds one persistent control at the left (Create more).
 *   At the right, the note slot (the blocked reason while `blockedReason` is
 *   set, otherwise `footerNote`: "Created T-FV16 · Open", "Nothing changes
 *   until you apply."), a text-only ghost Cancel and one 32px primary with
 *   optional leading `primaryIcon` and key hint. Never X plus a "Done": a
 *   dialog with nothing to confirm is the wrong surface.
 *
 * Sizes: `sm` 480 for confirms, `md` 640 for forms and pickers (default),
 * `lg` 920 for review and compare. A multi-step flow keeps one size.
 * Focus starts in the first field; a `destructive` confirm starts on Cancel.
 * It returns to the opener (or `returnFocus`). Never open a dialog from a
 * dialog: replace this one's content instead.
 */
export function DialogShell({
  open,
  onOpenChange,
  onExitComplete,
  title,
  titleIcon,
  titleDot,
  description,
  size = "md",
  primaryLabel,
  primaryRef,
  primaryIcon,
  primaryVariant = "default",
  cancelLabel = "Cancel",
  cancelRef,
  blockedReason,
  blockedReasonId,
  onSubmit,
  onCancel,
  returnFocus,
  resolveReturnFocus,
  footerLeading,
  footerNote,
  error,
  primaryShortcut,
  submitShortcut = false,
  showClose = true,
  initialFocus,
  primaryFirst = false,
  children,
  busy = false,
  preventDismiss = false,
  tabs,
  bodyBoundary = "none",
  variant = "default",
  expanded = false,
  headerActions,
  onKeyDownCapture,
}: {
  /** `centered`: a short Agent dialog in the middle of the window, under a 48px header. */
  variant?: "default" | "centered" | "create" | "capture" | "modal-capture";
  expanded?: boolean;
  headerActions?: ReactNode;
  onKeyDownCapture?: KeyboardEventHandler<HTMLFormElement>;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Called after the closing content has left Radix Presence. */
  onExitComplete?: () => void;
  title: string;
  titleIcon?: LucideIcon;
  titleDot?: StatusDotTone;
  description?: ReactNode;
  size?: "sm" | "md" | "lg";
  /**
   * The primary's label; null where there is nothing to confirm (an empty
   * review), so the footer holds only the dismissing button.
   */
  primaryLabel: string | null;
  /** A multi-step flow can focus the next primary action without reopening. */
  primaryRef?: RefObject<HTMLButtonElement | null>;
  /** Optional leading 14px icon for the primary commit button; Cancel stays text-only. */
  primaryIcon?: ReactNode;
  /** `destructive` when confirming stops or removes something. */
  primaryVariant?: "default" | "destructive";
  /** The dismissing button, when Cancel would mislead: Later, Close. */
  cancelLabel?: string;
  /** A refreshed review can return to the same safe action without reopening. */
  cancelRef?: RefObject<HTMLButtonElement | null>;
  /** Why the primary is unavailable ("Add a title to create."); null once valid. */
  blockedReason: string | null;
  /** ID for the footer message so a field can reference its validation text. */
  blockedReasonId?: string;
  onSubmit: () => void;
  /** Cancel only (not Escape or an outside click): discard the draft. */
  onCancel?: () => void;
  /** Where focus goes on close when the opener no longer exists. */
  returnFocus?: RefObject<HTMLElement | null>;
  resolveReturnFocus?: () => HTMLElement | null;
  /** One persistent control at the footer's left edge (the Create more switch). */
  footerLeading?: ReactNode;
  /** The note slot while the primary is available: a count, a result, a consequence. */
  footerNote?: ReactNode;
  /**
   * The failure of the last submit, shown above the footer; the dialog stays
   * open. A string becomes a compact error Alert; pass a FailureAlert for a
   * described failure with Retry and Details.
   */
  error?: ReactNode;
  /** Advertises a shortcut handled by the consumer. */
  primaryShortcut?: ShortcutId;
  /** Enables the shared form submit shortcut and its primary button hint. */
  submitShortcut?: boolean;
  /** The corner Close button; off where the footer holds the only two ways out. */
  showClose?: boolean;
  /**
   * Where focus starts: the first field (default), the primary, or Cancel
   * (the default for a destructive confirm), or a field's explicit ref.
   */
  initialFocus?: "first" | "primary" | "cancel" | RefObject<HTMLElement | null>;
  /** Tab reaches the primary button before the dismissing one; both stay where they are drawn. */
  primaryFirst?: boolean;
  children?: ReactNode;
  /** A write is in flight. Submitting again and dismissing wait for its result. */
  busy?: boolean;
  /** Keep the dialog open while the current primary action is still needed. */
  preventDismiss?: boolean;
  /**
   * A view switch under the header (Upload, Existing files, Google Drive): a
   * SegmentedControl that stays put while the body below it changes.
   */
  tabs?: ReactNode;
  /** Separate a long review from its fixed header while its body scrolls. */
  bodyBoundary?: "none" | "divider";
}) {
  const defaultReasonId = useId();
  const reasonId = blockedReasonId ?? defaultReasonId;
  const blocked = blockedReason !== null;
  const internalPrimary = useRef<HTMLButtonElement>(null);
  const primary = primaryRef ?? internalPrimary;
  const internalDismiss = useRef<HTMLButtonElement>(null);
  const dismiss = cancelRef ?? internalDismiss;
  const focus =
    initialFocus ?? (primaryVariant === "destructive" ? "cancel" : "first");
  const note = blockedReason ?? footerNote;
  const compact = variant !== "default";
  const capture = variant === "capture" || variant === "modal-capture";
  const modal = variant !== "capture";
  const TitleIcon = titleIcon ?? (capture ? FilePlus2 : null);
  const canSubmit = !blocked && !busy;
  const canDismiss = !busy && !preventDismiss;
  const shortcut = submitShortcut ? "dialog-submit-form" : primaryShortcut;
  const header = (
    <div
      data-slot="dialog-shell-header"
      className={
        compact
          ? "dialog-shell-compact-header"
          : "dialog-shell-header flex flex-col gap-1"
      }
    >
      <DialogTitle data-has-lead={titleDot || TitleIcon ? "" : undefined}>
        {titleDot && <StatusDot tone={titleDot} />}
        {TitleIcon && (
          <TitleIcon data-slot="dialog-title-icon" aria-hidden="true" />
        )}
        {title}
      </DialogTitle>
      <DialogDescription className={description ? "" : "sr-only"}>
        {description ?? title}
      </DialogDescription>
    </div>
  );
  const cancel = (
    <DialogClose asChild key="cancel">
      <Button
        ref={dismiss}
        type="button"
        variant={
          variant === "create"
            ? "outline"
            : variant === "centered"
              ? "ghost-foreground"
              : "ghost"
        }
        size="sm"
        onClick={onCancel}
        disabled={!canDismiss}
      >
        {cancelLabel}
      </Button>
    </DialogClose>
  );
  const submit = primaryLabel !== null && (
    <Button
      key="submit"
      ref={primary}
      type="submit"
      variant={primaryVariant}
      size="sm"
      // Ahead of Cancel in the tab order, it is still drawn after it.
      {...(primaryFirst && { className: "order-1" })}
      // A blocked primary during a write in flight (Replacing…) keeps its place,
      // its width and focus; it does not drop out of the tab order.
      disabled={blocked && !busy}
      busy={busy}
      aria-keyshortcuts={shortcut && ariaKeyShortcuts(shortcut)}
      {...(blocked && { "aria-describedby": reasonId })}
      // Submits here rather than through the form's default action, which an
      // ancestor in the React tree (a rich editor holding the opener) may
      // cancel. Enter in a field still clicks this button.
      onClick={(event) => {
        event.preventDefault();
        if (canSubmit) onSubmit();
      }}
    >
      {primaryIcon && (
        <span
          data-slot="dialog-primary-icon"
          aria-hidden="true"
          className="inline-flex shrink-0 items-center"
        >
          {primaryIcon}
        </span>
      )}
      {primaryLabel}
      {shortcut && <ButtonKeyHint>{shortcutLabel(shortcut)}</ButtonKeyHint>}
    </Button>
  );
  return (
    <Dialog
      modal={modal}
      open={open}
      onOpenChange={(next) => {
        if (canDismiss) onOpenChange(next);
      }}
    >
      <DialogContent
        size={size}
        surface={variant}
        expanded={expanded}
        overlay={modal}
        variant="flush"
        showCloseButton={false}
        inert={!open || undefined}
        onCloseAutoFocus={() => {
          if (!open) onExitComplete?.();
        }}
        // Escape that confirms an IME candidate belongs to the field, not the dialog.
        onEscapeKeyDown={(event) => {
          if (event.isComposing || event.keyCode === 229)
            event.preventDefault();
        }}
        {...(returnFocus && { returnFocus })}
        {...(resolveReturnFocus && { resolveReturnFocus })}
        {...(focus !== "first" && {
          onOpenAutoFocus: (event: Event) => {
            const target =
              focus === "primary"
                ? primary
                : focus === "cancel"
                  ? dismiss
                  : focus;
            if (target.current) {
              event.preventDefault();
              target.current.focus({ preventScroll: true });
            }
          },
        })}
      >
        {tabs && (
          <>
            {header}
            {/* Outside the form: a SegmentedControl's radios are view choices,
                not fields the form submits. */}
            <div className="shrink-0 px-4 pt-4">{tabs}</div>
          </>
        )}
        <form
          onKeyDownCapture={onKeyDownCapture}
          onKeyDown={(event) => {
            if (
              !submitShortcut ||
              event.defaultPrevented ||
              event.nativeEvent.isComposing ||
              event.keyCode === 229 ||
              !(event.target instanceof Element) ||
              event.target.closest("form") !== event.currentTarget ||
              !matchesShortcut(event.nativeEvent, "dialog-submit-form")
            )
              return;
            event.preventDefault();
            event.stopPropagation();
            if (canSubmit && !event.repeat) onSubmit();
          }}
          className={`dialog-shell-form min-w-0 ${tabs ? "" : "relative"}`}
          onSubmit={(event) => {
            event.preventDefault();
            // A dialog opened from another dialog's form (Attach file inside New
            // ticket) is portalled, but React still bubbles its submit there.
            event.stopPropagation();
            if (canSubmit) onSubmit();
          }}
        >
          {!tabs && header}
          {children && (
            <div
              className="dialog-shell-body flex flex-col gap-2"
              data-boundary={bodyBoundary}
            >
              {children}
            </div>
          )}
          {error && (
            <div className="shrink-0 px-4 pb-4">
              {typeof error === "string" ? (
                <Alert tone="error" size="compact">
                  <AlertDescription>{error}</AlertDescription>
                </Alert>
              ) : (
                error
              )}
            </div>
          )}
          <div className="dialog-shell-footer flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1">
            {footerLeading}
            <p id={reasonId} className="dialog-shell-note min-w-40 flex-1">
              {note}
            </p>
            {!capture && (
              <div className="ml-auto flex flex-wrap justify-end gap-2">
                {primaryFirst ? [submit, cancel] : [cancel, submit]}
              </div>
            )}
          </div>
          {/* Last in the tab order, drawn on the title line. */}
          {showClose && (
            <div
              className={
                compact
                  ? "dialog-shell-compact-actions"
                  : "absolute top-3 right-3"
              }
            >
              {headerActions}
              <DialogClose asChild>
                <IconButton
                  type="button"
                  variant="ghost"
                  size={variant === "centered" ? "icon-control" : "icon-sm"}
                  label="Close"
                  {...(onCancel && { onClick: onCancel })}
                  disabled={!canDismiss}
                >
                  <DesktopIcon name="X" />
                </IconButton>
              </DialogClose>
            </div>
          )}
        </form>
      </DialogContent>
    </Dialog>
  );
}
