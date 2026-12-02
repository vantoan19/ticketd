import {
  useId,
  useRef,
  type ReactElement,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Popover,
  PopoverAnchor,
  PopoverBody,
  PopoverContent,
  PopoverFooter,
  PopoverTrigger,
} from "@/components/ui/popover";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import type { FailureDescription } from "@/lib/api/describe-failure";
import "./confirm-popover.css";

type ConfirmPopoverBaseProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: string;
  /** Leading 14px icon for the question and the confirm button. */
  icon?: ReactNode;
  confirmLabel: string;
  confirmVariant?: "destructive" | "default";
  cancelLabel?: string;
  busy?: boolean;
  error?: FailureDescription | null;
  onConfirm: () => void;
  onOpenAutoFocus?: () => void;
  onCloseAutoFocus?: () => void;
};

type ConfirmPopoverProps = ConfirmPopoverBaseProps &
  (
    | { trigger: ReactElement; anchor?: never; returnFocus?: never }
    | {
        /** Anchor and restore focus to the menu trigger when opened by a menu item. */
        anchor: ReactElement;
        trigger?: never;
        returnFocus: RefObject<HTMLElement | null>;
      }
  );

/**
 * Shared inline confirmation popover for lightweight, single-item local
 * confirms (DESIGN.md section 11). Always renders `role="alertdialog"`, a
 * 280–300px panel with a leading 14px semantic icon, single consequence copy,
 * optional compact inline FailureAlert above the hairline, and a transparent
 * F2 Edge-to-Edge Hairline footer holding text-only Cancel and icon-led
 * Confirm bottom-right.
 */
export function ConfirmPopover({
  open,
  onOpenChange,
  trigger,
  anchor,
  title,
  description,
  icon,
  confirmLabel,
  confirmVariant = "default",
  cancelLabel = "Cancel",
  busy = false,
  error,
  onConfirm,
  returnFocus,
  onOpenAutoFocus,
  onCloseAutoFocus,
}: ConfirmPopoverProps) {
  const titleId = useId();
  const descriptionId = useId();
  const cancelRef = useRef<HTMLButtonElement>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (busy && !next) return;
        onOpenChange(next);
      }}
    >
      {trigger !== undefined ? (
        <PopoverTrigger asChild>{trigger}</PopoverTrigger>
      ) : (
        <PopoverAnchor asChild>{anchor}</PopoverAnchor>
      )}
      <PopoverContent
        variant="confirm"
        // The compact first view can fit below the anchor before a failure has
        // enough room there. Radix can still flip the expanded view when needed.
        side={error ? "top" : "bottom"}
        align="end"
        role="alertdialog"
        aria-labelledby={titleId}
        aria-describedby={descriptionId}
        data-confirm-variant={confirmVariant}
        onOpenAutoFocus={(event) => {
          onOpenAutoFocus?.();
          event.preventDefault();
          const target =
            confirmVariant === "destructive" && !busy
              ? cancelRef.current
              : confirmRef.current;
          target?.focus({ preventScroll: true });
        }}
        onCloseAutoFocus={(event) => {
          const target = returnFocus?.current;
          if (target?.isConnected && !preserveNewerFocus(event)) {
            event.preventDefault();
            target.focus({ preventScroll: true });
          }
          onCloseAutoFocus?.();
        }}
        onEscapeKeyDown={(event) => {
          if (busy || event.isComposing || event.keyCode === 229)
            event.preventDefault();
        }}
        onInteractOutside={(event) => {
          if (busy) event.preventDefault();
        }}
      >
        <PopoverBody>
          <div className="ui-confirm-popover-content">
            <div className="ui-confirm-popover-header">
              {icon && (
                <span
                  data-slot="confirm-popover-icon"
                  aria-hidden="true"
                  className="ui-confirm-popover-icon"
                >
                  {icon}
                </span>
              )}
              <div className="ui-confirm-popover-copy">
                <h2 id={titleId} className="ui-confirm-popover-title">
                  {title}
                </h2>
                <p
                  id={descriptionId}
                  className="ui-confirm-popover-description"
                >
                  {description}
                </p>
              </div>
            </div>
            {error && (
              <FailureAlert
                size="compact"
                failure={error}
                {...(!busy && {
                  onRetry: () => {
                    // Retry is hidden while busy. Keep focus on the confirm
                    // action that stays in the popover through the write.
                    confirmRef.current?.focus({ preventScroll: true });
                    onConfirm();
                  },
                })}
              />
            )}
          </div>
        </PopoverBody>
        <PopoverFooter
          trailing={
            <>
              <Button
                ref={cancelRef}
                type="button"
                variant="ghost"
                size="compact"
                disabled={busy}
                onClick={() => onOpenChange(false)}
              >
                {cancelLabel}
              </Button>
              <Button
                ref={confirmRef}
                type="button"
                variant={confirmVariant}
                size="compact"
                busy={busy}
                onClick={onConfirm}
              >
                {icon && (
                  <span
                    aria-hidden="true"
                    className="inline-flex shrink-0 items-center"
                  >
                    {icon}
                  </span>
                )}
                {confirmLabel}
              </Button>
            </>
          }
        />
      </PopoverContent>
    </Popover>
  );
}
