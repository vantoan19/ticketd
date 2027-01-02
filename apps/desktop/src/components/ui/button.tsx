import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";
import { Slot } from "radix-ui";
import "./density.css";

const buttonVariants = cva(
  "ui-button inline-flex shrink-0 items-center data-busy:pointer-events-none justify-center gap-2 whitespace-nowrap disabled:pointer-events-none [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg]:size-4",
  {
    variants: {
      variant: {
        default: "ui-button-primary",
        destructive: "ui-button-destructive",
        outline: "ui-button-outline",
        paper: "ui-button-paper",
        edge: "ui-button-edge",
        property: "ui-button-property",
        secondary: "ui-button-secondary",
        ghost: "ui-button-ghost",
        "ghost-foreground": "ui-button-ghost ui-button-ghost-foreground",
        "ghost-destructive": "ui-button-ghost ui-button-ghost-destructive",
        attention: "ui-button-ghost ui-button-attention",
        link: "ui-button-link",
        card: "ui-button-card",
      },
      size: {
        default: "h-10 px-4",
        xs: "h-8 px-2",
        compact: "h-7 gap-1.5 px-2.5 [&_svg]:size-3.5",
        // The Agent and discussion screens' controls: 28px with a 16px icon.
        control: "h-7 gap-2 px-2",
        // Field actions keep their width when disabled. The picker preserves the mark inside it.
        "field-action": "h-7 gap-2 px-3 [&_svg]:size-3.5",
        "field-picker": "h-7 gap-1.5 px-2 [&>svg]:size-3.5",
        suggestion: "ui-button-suggestion",
        "compact-caption":
          "ui-button-compact-caption h-7 gap-1.5 px-2.5 [&_svg]:size-3.5",
        quiet: "ui-button-quiet px-2 [&_svg]:size-3.5",
        "heading-disclosure":
          "ui-button-heading-disclosure h-7 justify-start gap-1.5 ps-px pe-2 [&_svg]:size-3.5",
        "quiet-disclosure":
          "ui-button-quiet-disclosure h-auto max-w-full whitespace-normal wrap-anywhere px-1.5 py-0.5 text-start [&_svg]:size-3",
        "compact-wrap":
          "h-auto min-h-7 max-w-full gap-1.5 px-2.5 py-1 whitespace-normal wrap-anywhere text-start [&_svg]:size-3.5",
        "compact-responsive":
          "ui-button-compact-responsive h-7 gap-1.5 px-2.5 [&_svg]:size-3.5",
        sm: "h-8 px-3 [&_svg]:size-3.5",
        lg: "h-12 px-6",
        icon: "size-10",
        "icon-xs": "size-8",
        "icon-card": "size-6 [&_svg]:size-3.5",
        "icon-compact": "size-7",
        "icon-control": "ui-button-icon-control size-7",
        "icon-quiet": "ui-button-icon-quiet [&_svg]:size-3.5",
        card: "h-auto p-0",
        "popover-row": "ui-button-popover-row",
        "icon-sm": "size-8",
        "icon-row-action": "ui-button-icon-row-action size-6",
        "icon-lg": "size-12",
        // An action link inside a sentence or caption: no padding, the text's height.
        inline: "h-auto p-0 align-baseline",
      },
    },
    compoundVariants: [
      { variant: "default", size: "control", className: "px-3" },
      { variant: "destructive", size: "control", className: "px-3" },
    ],
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

/**
 * Keeps a busy button as wide as it was. The width is read only as `busy`
 * starts, before the label changes: reading it lays out the whole page.
 */
class KeepIdleWidth extends React.Component<{
  busy: boolean;
  button: React.RefObject<HTMLElement | null>;
}> {
  getSnapshotBeforeUpdate(previous: { busy: boolean }): number | null {
    const node = this.props.button.current;
    if (!node || previous.busy || !this.props.busy) return null;
    // Not getBoundingClientRect(): a dialog's opening animation scales the
    // button, and the width to keep is the layout one, with its fraction.
    const layout = parseFloat(getComputedStyle(node).width);
    return Number.isFinite(layout) ? layout : node.offsetWidth;
  }
  componentDidUpdate(
    previous: { busy: boolean },
    _state: unknown,
    width: number | null,
  ) {
    const node = this.props.button.current;
    if (!node || previous.busy === this.props.busy) return;
    node.style.minWidth = width ? `${width}px` : "";
  }
  render() {
    return null;
  }
}

function Button({
  className,
  variant = "default",
  size = "default",
  asChild = false,
  readOnly = false,
  busy,
  onClick,
  ref,
  ...props
}: React.ComponentProps<"button"> &
  VariantProps<typeof buttonVariants> & {
    asChild?: boolean;
    /** Shows a disabled control at full strength, for content that is viewable but locked. */
    readOnly?: boolean;
    /**
     * An action is under way. The button looks disabled and does nothing, but
     * stays focusable (so focus is not dropped on the page) and keeps the width
     * it had, so a shorter label ("Installing…") does not move its neighbours.
     */
    busy?: boolean;
  }) {
  const Comp = asChild ? Slot.Root : "button";
  const own = React.useRef<HTMLElement | null>(null);
  const setRef = React.useCallback(
    (node: HTMLButtonElement | null) => {
      own.current = node;
      let cleanup: ReturnType<React.RefCallback<HTMLButtonElement>>;
      if (typeof ref === "function") cleanup = ref(node);
      else if (ref) ref.current = node;
      // Returning a cleanup makes React skip the null call, so forward both:
      // the caller's own cleanup when it gave one, the null call when not.
      return () => {
        own.current = null;
        if (typeof cleanup === "function") cleanup();
        else if (typeof ref === "function") ref(null);
        else if (ref) ref.current = null;
      };
    },
    [ref],
  );

  return (
    <>
      <Comp
        ref={setRef}
        data-slot="button"
        data-variant={variant}
        data-size={size}
        data-readonly={readOnly || undefined}
        data-busy={busy || undefined}
        className={cn(buttonVariants({ variant, size, className }))}
        {...(busy && { "aria-disabled": true, "aria-busy": true })}
        {...((onClick || busy) && {
          onClick: (event: React.MouseEvent<HTMLButtonElement>) => {
            // Also stops a busy submit button from submitting its form again.
            if (busy) event.preventDefault();
            else onClick?.(event);
          },
        })}
        {...props}
      />
      {/* After the button, so its ref is set again before the width is. */}
      {busy !== undefined && <KeepIdleWidth busy={busy} button={own} />}
    </>
  );
}

/**
 * Subtle inline monospace shortcut hint inside an action button (for example
 * `E`, `R`, `H`, `1`, `2`, `3`, `⌘↵`), rendered without a keycap box.
 * Defaults to `aria-hidden="true"` so it never pollutes the button's
 * accessible name; pair with `aria-keyshortcuts` on the button when a live
 * shortcut is bound.
 */
function ButtonKeyHint({
  className,
  "aria-hidden": ariaHidden = true,
  ...props
}: React.ComponentProps<"kbd">) {
  return (
    <kbd
      data-slot="button-key-hint"
      aria-hidden={ariaHidden}
      className={cn("ui-button-key-hint", className)}
      {...props}
    />
  );
}

export { Button, ButtonKeyHint };
