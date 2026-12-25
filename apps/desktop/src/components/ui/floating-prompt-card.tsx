import { use, useId, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useIsPresent } from "motion/react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { CardFooter } from "@/components/ui/card";
import { FailureDetails } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Appear } from "@/components/ui/motion";
import { StatusDot } from "@/components/ui/status-dot";
import { StatusLineClearanceContext } from "@/components/ui/use-status-line";
import "./floating-prompt-card.css";

export type FloatingPromptTone = "unread" | "attention" | "neutral";

export type FloatingPromptLinkAction = {
  label: string;
  onClick: () => void;
  disabled?: boolean | undefined;
};

export type FloatingPromptPrimaryAction = {
  label: string;
  icon?: ReactNode | undefined;
  onClick: () => void;
  busy?: boolean | undefined;
  disabled?: boolean | undefined;
};

export type FloatingPromptCardProps = {
  tone: FloatingPromptTone;
  title: string;
  /** Optional monospace version or record reference beside the title. */
  reference?: string | undefined;
  description?: ReactNode | undefined;
  /** Optional raw diagnostic text hidden behind an anchored Details popover. */
  details?: string | undefined;
  /** Optional quiet auxiliary link anchored bottom-left. */
  linkAction?: FloatingPromptLinkAction | undefined;
  /** Optional primary commit action anchored bottom-right. */
  primaryAction?: FloatingPromptPrimaryAction | undefined;
  onDismiss: () => void;
};

/**
 * Persistent bottom-right floating prompt for multi-action announcements such
 * as app updates. Portals independently of the bottom-centre `StatusLineRegion`
 * so transient Undo/outcome toasts never hide or collide with it.
 */
export function FloatingPromptCard({
  tone,
  title,
  reference,
  description,
  details,
  linkAction,
  primaryAction,
  onDismiss,
}: FloatingPromptCardProps) {
  const titleId = useId();
  const present = useIsPresent();
  const setPrompt = use(StatusLineClearanceContext)?.setPrompt;
  const cardRef = useRef<HTMLElement>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const hasLeading = Boolean(linkAction || details);
  const hasFooter = hasLeading || Boolean(primaryAction);
  function dismiss() {
    if (cardRef.current?.contains(document.activeElement)) {
      previousFocus.current?.focus({ preventScroll: true });
    }
    onDismiss();
  }

  return createPortal(
    <div
      ref={setPrompt}
      data-slot="floating-prompt-slot"
      className="ui-floating-prompt-slot"
      inert={!present}
    >
      <Appear rise="overlay">
        <section
          ref={cardRef}
          data-slot="floating-prompt-card"
          data-tone={tone}
          role={tone === "attention" ? "alert" : "region"}
          aria-labelledby={titleId}
          className="ui-floating-prompt-card"
          onFocus={(event) => {
            const previous = event.relatedTarget;
            if (
              event.currentTarget.contains(event.target) &&
              previous instanceof HTMLElement &&
              !event.currentTarget.contains(previous)
            ) {
              previousFocus.current = previous;
            }
          }}
          onKeyDown={(event) => {
            // A portaled Details popover owns its own Escape key.
            if (
              event.defaultPrevented ||
              !event.currentTarget.contains(event.target as Node)
            )
              return;
            if (event.key === "Escape") {
              event.stopPropagation();
              dismiss();
            }
          }}
        >
          <div className="ui-floating-prompt-body">
            <header className="ui-floating-prompt-header">
              <StatusDot tone={tone} size={8} />
              <div className="ui-floating-prompt-heading">
                <span id={titleId} className="ui-floating-prompt-title">
                  {title}
                </span>
                {reference && (
                  <span className="ui-floating-prompt-reference">
                    {reference}
                  </span>
                )}
              </div>
              <span className="ui-floating-prompt-dismiss">
                <IconButton
                  type="button"
                  label="Dismiss"
                  size="icon-card"
                  tooltipSide="top"
                  onClick={dismiss}
                >
                  <DesktopIcon name="X" size={14} />
                </IconButton>
              </span>
            </header>
            {description != null && (
              <p className="ui-floating-prompt-description">{description}</p>
            )}
          </div>
          {hasFooter && (
            <CardFooter
              leading={
                hasLeading && (
                  <>
                    {linkAction && (
                      <Button
                        type="button"
                        variant="link"
                        size="inline"
                        disabled={linkAction.disabled}
                        onClick={linkAction.onClick}
                      >
                        {linkAction.label}
                      </Button>
                    )}
                    {details && (
                      <FailureDetails
                        details={details}
                        variant="popover"
                        small
                      />
                    )}
                  </>
                )
              }
              trailing={
                primaryAction && (
                  <Button
                    type="button"
                    size="compact"
                    busy={primaryAction.busy ?? false}
                    disabled={primaryAction.disabled}
                    onClick={primaryAction.onClick}
                  >
                    {primaryAction.icon}
                    {primaryAction.label}
                  </Button>
                )
              }
            />
          )}
        </section>
      </Appear>
    </div>,
    document.body,
  );
}
