/** The two parts that float over the canvas, shared by everything that needs one. */
import { Fragment, type ReactNode, type Ref } from "react";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";

export type NoticeAction =
  | {
      label: string;
      run: () => void;
      /** The one the notice is mostly for. */
      primary?: boolean;
    }
  /** A control of its own, such as a menu; `label` names it. */
  | { label: string; node: ReactNode };

/** A notice at the top center: what is happening and what to do about it. */
export function CanvasNotice({
  className,
  title,
  sentence,
  actions = [],
  onClose,
  count = false,
}: {
  className?: string;
  title?: string | undefined;
  sentence: string;
  /** Only a count of what is on its way: any other notice stands in its place. */
  count?: boolean;
  actions?: NoticeAction[];
  onClose: () => void;
}) {
  return (
    <div
      className={cn("canvas-notice", className)}
      role="status"
      data-float=""
      data-count={count || undefined}
    >
      <div>
        {title && <strong>{title}</strong>}
        <p>{sentence}</p>
      </div>
      <span>
        {actions.map((action) =>
          "node" in action ? (
            <Fragment key={action.label}>{action.node}</Fragment>
          ) : (
            <Button
              key={action.label}
              variant={action.primary ? "default" : "outline"}
              size="compact"
              onClick={action.run}
            >
              {action.label}
            </Button>
          ),
        )}
        <IconButton label="Dismiss" size="icon-compact" onClick={onClose}>
          <DesktopIcon name="X" />
        </IconButton>
      </span>
    </div>
  );
}

/** A panel over the canvas at the right. */
export function CanvasPanel({
  ref,
  title,
  onClose,
  onEscape = onClose,
  children,
}: {
  ref?: Ref<HTMLElement>;
  title: string;
  onClose: () => void;
  /** Where Escape does more than close. */
  onEscape?: () => void;
  children: ReactNode;
}) {
  return (
    <section
      ref={ref}
      tabIndex={ref ? -1 : undefined}
      className="canvas-panel"
      aria-label={title}
      data-float=""
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        event.preventDefault();
        onEscape();
      }}
    >
      <header>
        <strong>{title}</strong>
        <IconButton
          label={`Close ${title}`}
          size="icon-compact"
          onClick={onClose}
        >
          <DesktopIcon name="X" />
        </IconButton>
      </header>
      {children}
    </section>
  );
}
