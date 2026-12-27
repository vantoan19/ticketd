import * as React from "react";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { useClosingOverlayRef } from "@/components/ui/use-closing-overlay-ref";
import { cn } from "cn";
import { Select as SelectPrimitive } from "radix-ui";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useOverlayBoundary } from "@/components/ui/overlay-boundary";
import { scrollHost } from "@/components/ui/scroll-host";
import { HighlightGroup } from "@/components/ui/highlight-group";
import { RowHighlight } from "@/components/ui/row-highlight";
import "./picker-density.css";

// Select scrolls in its content and its viewport; both are `layoutScroll` hosts
// so the highlight Glide measures its old row against the scroll.
const ScrollingContent = scrollHost(SelectPrimitive.Content);
const ScrollingViewport = scrollHost(SelectPrimitive.Viewport);

function Select({
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Root>) {
  return <SelectPrimitive.Root data-slot="select" {...props} />;
}

function SelectGroup({
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Group>) {
  return <SelectPrimitive.Group data-slot="select-group" {...props} />;
}

function SelectValue({
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Value>) {
  return <SelectPrimitive.Value data-slot="select-value" {...props} />;
}

function SelectTrigger({
  className,
  size = "default",
  variant = "default",
  readOnly = false,
  children,
  onKeyDown,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Trigger> & {
  size?: "compact" | "sm" | "default";
  /** `filled` has no outline: the fill alone marks the field. */
  variant?: "default" | "ghost" | "filled";
  /** Shows a disabled control at full strength, for content that is viewable but locked. */
  readOnly?: boolean;
}) {
  return (
    <SelectPrimitive.Trigger
      data-slot="select-trigger"
      data-size={size}
      data-variant={variant === "default" ? undefined : variant}
      data-readonly={readOnly || undefined}
      onKeyDown={(event) => {
        onKeyDown?.(event);
        // Radix commits the first matching item when a letter is typed on a
        // closed trigger. A keyboard user would change the value by brushing a
        // key: the highlight moves, and only Enter or a click commits.
        if (
          event.key.length === 1 &&
          event.key !== " " &&
          !event.ctrlKey &&
          !event.metaKey &&
          !event.altKey
        )
          event.preventDefault();
      }}
      className={cn(
        "ui-select flex w-fit max-w-full items-center justify-between gap-2 px-3 py-2 whitespace-nowrap disabled:cursor-not-allowed data-[placeholder]:text-muted-foreground data-[size=default]:h-10 data-[size=sm]:h-8 *:data-[slot=select-value]:truncate *:data-[slot=select-value]:flex *:data-[slot=select-value]:items-center *:data-[slot=select-value]:gap-2 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg]:size-4 data-[size=sm]:[&_svg]:size-3.5 [&_svg]:text-muted-foreground",
        size === "compact" && "h-(--control-height) px-2 py-0",
        className,
      )}
      {...props}
    >
      {children}
      <SelectPrimitive.Icon asChild>
        <DesktopIcon name="ChevronDown" size={size === "default" ? 16 : 14} />
      </SelectPrimitive.Icon>
    </SelectPrimitive.Trigger>
  );
}

/**
 * The list of a Select (P3): a popper below its trigger, flipping above only
 * on collision, 4px away, at least as wide as the trigger, inside the nearest
 * OverlayBoundary with 16px clearance. It opens with the current value
 * highlighted. `item-aligned` (the list over its own trigger) is not used.
 */
function SelectContent({
  className,
  ref,
  children,
  position = "popper",
  align = "start",
  sideOffset = 4,
  collisionPadding = 16,
  collisionBoundary,
  onCloseAutoFocus,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Content>) {
  const contentRef = useClosingOverlayRef(ref);
  const boundary = useOverlayBoundary();
  const group = React.useId();
  return (
    <SelectPrimitive.Portal>
      <ScrollingContent
        layoutScroll
        ref={contentRef}
        data-slot="select-content"
        className={cn(
          "ui-menu relative z-50 max-h-(--radix-select-content-available-height) min-w-32 origin-(--radix-select-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        position={position}
        align={align}
        {...(position === "popper" && {
          sideOffset,
          collisionBoundary: collisionBoundary ?? boundary,
        })}
        collisionPadding={collisionPadding}
        {...props}
        onCloseAutoFocus={(event) => {
          onCloseAutoFocus?.(event);
          if (!event.defaultPrevented) preserveNewerFocus(event);
        }}
      >
        <SelectScrollUpButton />
        <ScrollingViewport
          layoutScroll
          className={cn(
            "p-1",
            position === "popper" &&
              "h-(--radix-select-trigger-height) w-full min-w-(--radix-select-trigger-width) scroll-my-1",
          )}
        >
          <HighlightGroup value={group}>{children}</HighlightGroup>
        </ScrollingViewport>
        <SelectScrollDownButton />
      </ScrollingContent>
    </SelectPrimitive.Portal>
  );
}

function SelectLabel({
  className,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Label>) {
  return (
    <SelectPrimitive.Label
      data-slot="select-label"
      className={cn("px-2 py-1.5 text-xs text-muted-foreground", className)}
      {...props}
    />
  );
}

function SelectItem({
  className,
  children,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Item>) {
  return (
    <SelectPrimitive.Item
      data-slot="select-item"
      className={cn(
        "relative flex w-full cursor-default items-center gap-2 rounded-sm py-1.5 pr-8 pl-2 text-sm outline-hidden select-none focus:text-accent-foreground data-[disabled]:pointer-events-none data-[disabled]:text-(--disabled-foreground) [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5 [&_svg:not([class*='text-'])]:text-muted-foreground *:[span]:last:flex *:[span]:last:items-center *:[span]:last:gap-2",
        className,
      )}
      {...props}
    >
      <RowHighlight />
      <span
        data-slot="select-item-indicator"
        className="absolute right-2 flex size-3.5 items-center justify-center"
      >
        <SelectPrimitive.ItemIndicator>
          <DesktopIcon name="Check" size={14} />
        </SelectPrimitive.ItemIndicator>
      </span>
      <SelectPrimitive.ItemText>{children}</SelectPrimitive.ItemText>
    </SelectPrimitive.Item>
  );
}

function SelectSeparator({
  className,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.Separator>) {
  return (
    <SelectPrimitive.Separator
      data-slot="select-separator"
      className={cn(
        "pointer-events-none -mx-1 my-1 h-px bg-(--group-hairline)",
        className,
      )}
      {...props}
    />
  );
}

function SelectScrollUpButton({
  className,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.ScrollUpButton>) {
  return (
    <SelectPrimitive.ScrollUpButton
      data-slot="select-scroll-up-button"
      className={cn(
        "flex cursor-default items-center justify-center py-1",
        className,
      )}
      {...props}
    >
      <DesktopIcon name="ChevronUp" />
    </SelectPrimitive.ScrollUpButton>
  );
}

function SelectScrollDownButton({
  className,
  ...props
}: React.ComponentProps<typeof SelectPrimitive.ScrollDownButton>) {
  return (
    <SelectPrimitive.ScrollDownButton
      data-slot="select-scroll-down-button"
      className={cn(
        "flex cursor-default items-center justify-center py-1",
        className,
      )}
      {...props}
    >
      <DesktopIcon name="ChevronDown" />
    </SelectPrimitive.ScrollDownButton>
  );
}

export {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectScrollDownButton,
  SelectScrollUpButton,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
};
