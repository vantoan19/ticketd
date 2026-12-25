import * as React from "react";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { useClosingOverlayRef } from "@/components/ui/use-closing-overlay-ref";
import { cn } from "cn";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DropdownMenu as DropdownMenuPrimitive } from "radix-ui";
import { useOverlayBoundary } from "@/components/ui/overlay-boundary";
import { scrollHost } from "@/components/ui/scroll-host";
import { HighlightGroup } from "@/components/ui/highlight-group";
import { RowHighlight } from "@/components/ui/row-highlight";
import { useOnPageHide } from "@/components/layout/page-leave";
import "./menu.css";

/** Whether this menu level reserves the indicator column on every row (see context-menu.tsx). */
const IndicatorColumn = React.createContext(false);
/** Room for the 14px indicator plus its 8px gap: keys and meta end 30px from the row edge. */
const reserve = "pr-7.5";

/** Consumes the flag set when a menu closes because its enclosing page hid. */
const ConsumePageHideClose = React.createContext<(() => boolean) | null>(null);

function DropdownMenu({
  open: controlled,
  defaultOpen = false,
  onOpenChange,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Root>) {
  const [own, setOwn] = React.useState(defaultOpen);
  const open = controlled ?? own;
  const closedByPageHideRef = React.useRef(false);
  const consumePageHideClose = React.useCallback(() => {
    if (!closedByPageHideRef.current) return false;
    closedByPageHideRef.current = false;
    return true;
  }, []);
  const change = (next: boolean) => {
    if (next) closedByPageHideRef.current = false;
    if (controlled === undefined) setOwn(next);
    onOpenChange?.(next);
  };
  useOnPageHide(open, () => {
    closedByPageHideRef.current = true;
    change(false);
  });
  return (
    <ConsumePageHideClose value={consumePageHideClose}>
      <DropdownMenuPrimitive.Root
        data-slot="dropdown-menu"
        open={open}
        onOpenChange={change}
        {...props}
      >
        {children}
      </DropdownMenuPrimitive.Root>
    </ConsumePageHideClose>
  );
}

function DropdownMenuPortal({
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Portal>) {
  return (
    <DropdownMenuPrimitive.Portal data-slot="dropdown-menu-portal" {...props} />
  );
}

// The lists scroll their rows, so they are `layoutScroll` hosts: the highlight
// Glide measures its old row against the scroll (DESIGN.md section 12).
const ScrollingContent = scrollHost(DropdownMenuPrimitive.Content);
const ScrollingSubContent = scrollHost(DropdownMenuPrimitive.SubContent);

function DropdownMenuTrigger({
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Trigger>) {
  return (
    <DropdownMenuPrimitive.Trigger
      data-slot="dropdown-menu-trigger"
      {...props}
    />
  );
}

/**
 * A menu (Paper & Dot, P3): actions or choices, below the trigger, inside the
 * nearest OverlayBoundary with 16px clearance, 220–280px wide by content, 5px
 * container padding. Standard rows are 28px with a 14px leading icon column, full-bleed
 * 1px `--group-hairline` dividers, and quiet right-aligned monospace shortcuts.
 * Destructive rows go last after a divider with `--error-surface` hover. Never
 * a one-item menu: make that one action a direct button.
 */
function DropdownMenuContent({
  className,
  ref,
  sideOffset = 4,
  collisionPadding = 16,
  collisionBoundary,
  onCloseAutoFocus,
  indicators = false,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Content> & {
  /** Reserve the indicator column: a row holds a submenu, check or radio. */
  indicators?: boolean;
}) {
  const contentRef = useClosingOverlayRef(ref);
  const boundary = useOverlayBoundary();
  const consumePageHideClose = React.useContext(ConsumePageHideClose);
  const group = React.useId();
  return (
    <DropdownMenuPrimitive.Portal>
      <ScrollingContent
        layoutScroll
        ref={contentRef}
        data-slot="dropdown-menu-content"
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        collisionBoundary={collisionBoundary ?? boundary}
        className={cn(
          "ui-menu z-50 max-h-(--radix-dropdown-menu-content-available-height) min-w-32 origin-(--radix-dropdown-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        {...props}
        onCloseAutoFocus={(event) => {
          if (consumePageHideClose?.()) {
            event.preventDefault();
            return;
          }
          onCloseAutoFocus?.(event);
          if (!event.defaultPrevented) preserveNewerFocus(event);
        }}
      >
        <IndicatorColumn value={indicators}>
          <HighlightGroup value={group}>{children}</HighlightGroup>
        </IndicatorColumn>
      </ScrollingContent>
    </DropdownMenuPrimitive.Portal>
  );
}

function DropdownMenuGroup({
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Group>) {
  return (
    <DropdownMenuPrimitive.Group data-slot="dropdown-menu-group" {...props} />
  );
}

/**
 * One action row: [14px icon] label · meta (DropdownMenuShortcut).
 * `reason` says why a disabled row is unavailable, on a 12/16 line under the
 * label that stays readable (no opacity); it also describes the row.
 */
function DropdownMenuItem({
  className,
  inset,
  variant = "default",
  reason,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Item> & {
  inset?: boolean;
  variant?: "default" | "destructive";
  reason?: React.ReactNode;
}) {
  const reasonId = React.useId();
  const reserved = React.use(IndicatorColumn);
  return (
    <DropdownMenuPrimitive.Item
      data-slot="dropdown-menu-item"
      data-inset={inset}
      data-variant={variant}
      data-reason={reason ? "" : undefined}
      {...(reason && { "aria-describedby": reasonId })}
      className={cn(
        "relative flex min-h-8 cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none focus:text-accent-foreground data-[disabled]:pointer-events-none data-[disabled]:text-(--disabled-foreground) data-[inset]:pl-8 data-[variant=destructive]:text-destructive data-[variant=destructive]:focus:text-destructive [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5 [&_svg:not([class*='text-'])]:text-muted-foreground",
        reserved && reserve,
        className,
      )}
      {...props}
    >
      {children}
      {reason && (
        <span
          id={reasonId}
          data-slot="dropdown-menu-item-reason"
          aria-hidden="true"
        >
          {reason}
        </span>
      )}
      {/* After the children: styles.css reads `> svg:first-child` for icon alignment. */}
      <RowHighlight />
    </DropdownMenuPrimitive.Item>
  );
}

function DropdownMenuCheckboxItem({
  className,
  children,
  checked,
  onSelect,
  keepOpen = true,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.CheckboxItem> & {
  /** Set false where checking the row should also close the menu. */
  keepOpen?: boolean;
}) {
  return (
    <DropdownMenuPrimitive.CheckboxItem
      data-slot="dropdown-menu-checkbox-item"
      className={cn(
        "relative flex min-h-8 cursor-default items-center gap-2 rounded-sm py-1.5 pr-7.5 pl-2 text-sm outline-hidden select-none focus:text-accent-foreground data-[disabled]:pointer-events-none data-[disabled]:text-(--disabled-foreground) [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5 [&_svg:not([class*='text-'])]:text-muted-foreground",
        className,
      )}
      checked={checked}
      // A multi-choice menu stays open while checks are toggled (P3).
      onSelect={(event) => {
        onSelect?.(event);
        if (keepOpen) event.preventDefault();
      }}
      {...props}
    >
      {children}
      {/* One selection mark across the app: a trailing check (P3). */}
      <span
        data-slot="dropdown-menu-check"
        className="pointer-events-none absolute right-2 flex size-3.5 items-center justify-center"
      >
        <DropdownMenuPrimitive.ItemIndicator>
          <DesktopIcon name="Check" size={14} />
        </DropdownMenuPrimitive.ItemIndicator>
      </span>
      <RowHighlight />
    </DropdownMenuPrimitive.CheckboxItem>
  );
}

function DropdownMenuRadioGroup({
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.RadioGroup>) {
  return (
    <DropdownMenuPrimitive.RadioGroup
      data-slot="dropdown-menu-radio-group"
      {...props}
    />
  );
}

function DropdownMenuRadioItem({
  className,
  children,
  count,
  fillSelected = false,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.RadioItem> & {
  /** An available count shares the trailing slot with the selection check. */
  count?: number | undefined;
  fillSelected?: boolean;
}) {
  return (
    <DropdownMenuPrimitive.RadioItem
      data-slot="dropdown-menu-radio-item"
      className={cn(
        "relative flex min-h-8 cursor-default items-center gap-2 rounded-sm py-1.5 pr-7.5 pl-2 text-sm outline-hidden select-none focus:text-accent-foreground data-[disabled]:pointer-events-none data-[disabled]:text-(--disabled-foreground) [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5 [&_svg:not([class*='text-'])]:text-muted-foreground",
        count !== undefined && "group/menu-radio data-[state=unchecked]:pr-2",
        fillSelected && "data-[state=checked]:bg-accent",
        className,
      )}
      {...props}
    >
      {children}
      {count !== undefined && (
        <Count className="ml-auto group-data-[state=checked]/menu-radio:sr-only">
          {count}
        </Count>
      )}
      {/* The current value wears a trailing check, as in every choice list (P3). */}
      <span
        data-slot="dropdown-menu-check"
        className="pointer-events-none absolute right-2 flex size-3.5 items-center justify-center"
      >
        <DropdownMenuPrimitive.ItemIndicator>
          <DesktopIcon name="Check" size={14} />
        </DropdownMenuPrimitive.ItemIndicator>
      </span>
      <RowHighlight />
    </DropdownMenuPrimitive.RadioItem>
  );
}

function DropdownMenuLabel({
  className,
  inset,
  size = "default",
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Label> & {
  inset?: boolean;
  size?: "default" | "compact";
}) {
  return (
    <DropdownMenuPrimitive.Label
      data-slot="dropdown-menu-label"
      data-inset={inset}
      className={cn(
        // A section label (P3): 12/16 muted, never a second heading.
        "px-2 pb-1 text-xs/4 text-muted-foreground data-[inset]:pl-8",
        size === "compact" ? "pt-1.5" : "pt-2",
        className,
      )}
      {...props}
    />
  );
}

function DropdownMenuSeparator({
  className,
  variant = "default",
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Separator> & {
  variant?: "default" | "group";
}) {
  return (
    <DropdownMenuPrimitive.Separator
      data-slot="dropdown-menu-separator"
      data-variant={variant}
      className={cn("my-1 h-px", className)}
      {...props}
    />
  );
}

function DropdownMenuShortcut({
  className,
  "aria-hidden": ariaHidden = true,
  ...props
}: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="dropdown-menu-shortcut"
      aria-hidden={ariaHidden}
      className={cn(
        "ml-auto shrink-0 pl-3 text-xs font-medium tracking-normal tabular-nums text-(--disabled-foreground)",
        className,
      )}
      {...props}
    />
  );
}

/** A value beside the label (a time, "2 of 3"): caption size, sans, in the key column. */
function DropdownMenuMeta({
  className,
  ...props
}: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="context-menu-meta"
      className={cn(
        "ml-auto shrink-0 pl-3 text-xs text-muted-foreground tabular-nums",
        className,
      )}
      {...props}
    />
  );
}

const Submenu = React.createContext<{
  trigger: React.RefObject<HTMLDivElement | null>;
  close: () => void;
  renewOpenIntent: () => void;
} | null>(null);

function DropdownMenuSub({
  open: controlled,
  defaultOpen = false,
  onOpenChange,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Sub>) {
  const [own, setOwn] = React.useState(defaultOpen);
  const trigger = React.useRef<HTMLDivElement>(null);
  const retiredHover = React.useRef(false);
  const open = controlled ?? own;
  function change(next: boolean) {
    // Radix's pointer timer can outlive closing a submenu that was clicked open.
    if (next === open || (next && retiredHover.current)) return;
    retiredHover.current = !next;
    if (controlled === undefined) setOwn(next);
    onOpenChange?.(next);
  }
  function close() {
    change(false);
    trigger.current?.focus();
  }
  function renewOpenIntent() {
    retiredHover.current = false;
  }
  return (
    <Submenu value={{ trigger, close, renewOpenIntent }}>
      <DropdownMenuPrimitive.Sub
        data-slot="dropdown-menu-sub"
        open={open}
        onOpenChange={change}
        {...props}
      >
        {children}
      </DropdownMenuPrimitive.Sub>
    </Submenu>
  );
}

function DropdownMenuSubTrigger({
  className,
  ref,
  inset,
  children,
  onClick,
  onKeyDown,
  onPointerMove,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.SubTrigger> & {
  inset?: boolean;
}) {
  const reserved = React.use(IndicatorColumn);
  const submenu = React.use(Submenu);
  const trigger = submenu?.trigger;
  React.useImperativeHandle<HTMLDivElement | null, HTMLDivElement | null>(
    ref,
    () => trigger?.current ?? null,
  );
  return (
    <DropdownMenuPrimitive.SubTrigger
      ref={trigger}
      data-slot="dropdown-menu-sub-trigger"
      data-inset={inset}
      className={cn(
        "relative flex min-h-8 cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none focus:text-accent-foreground data-[inset]:pl-8 data-[state=open]:bg-accent data-[state=open]:text-accent-foreground [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5 [&_svg:not([class*='text-'])]:text-muted-foreground",
        reserved && reserve,
        className,
      )}
      {...props}
      onClick={(event) => {
        onClick?.(event);
        if (!event.defaultPrevented && !props.disabled)
          submenu?.renewOpenIntent();
      }}
      onKeyDown={(event) => {
        onKeyDown?.(event);
        if (
          event.defaultPrevented ||
          props.disabled ||
          event.target !== event.currentTarget
        )
          return;
        const dir = event.currentTarget
          .closest('[role="menu"]')
          ?.getAttribute("dir");
        const openArrow = dir === "rtl" ? "ArrowLeft" : "ArrowRight";
        if (
          event.key === openArrow ||
          event.key === "Enter" ||
          event.key === " "
        )
          submenu?.renewOpenIntent();
      }}
      onPointerMove={(event) => {
        onPointerMove?.(event);
        if (
          !event.defaultPrevented &&
          !props.disabled &&
          event.pointerType === "mouse"
        )
          submenu?.renewOpenIntent();
      }}
    >
      {children}
      <DesktopIcon
        name="ChevronRight"
        size={14}
        className={cn(
          "size-3.5",
          // With the column reserved, the chevron hangs in it like a check.
          reserved
            ? "pointer-events-none absolute top-1/2 right-2 -translate-y-1/2"
            : "ml-auto",
        )}
      />
      <RowHighlight />
    </DropdownMenuPrimitive.SubTrigger>
  );
}

/** Submenus escape the parent's scroll clip and share its pane boundaries. */
function DropdownMenuSubContent({
  className,
  ref,
  collisionPadding = 16,
  collisionBoundary,
  indicators = false,
  children,
  onEscapeKeyDown,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.SubContent> & {
  indicators?: boolean;
}) {
  const contentRef = useClosingOverlayRef(ref);
  const boundary = useOverlayBoundary();
  const group = React.useId();
  const submenu = React.use(Submenu);
  return (
    <DropdownMenuPrimitive.Portal>
      <ScrollingSubContent
        layoutScroll
        ref={contentRef}
        data-slot="dropdown-menu-sub-content"
        onEscapeKeyDown={(event) => {
          onEscapeKeyDown?.(event);
          if (!submenu || event.defaultPrevented) return;
          // Radix's default Escape closes the entire menu chain.
          event.preventDefault();
          submenu.close();
        }}
        collisionPadding={collisionPadding}
        collisionBoundary={collisionBoundary ?? boundary}
        className={cn(
          "ui-menu z-50 max-h-(--radix-dropdown-menu-content-available-height) min-w-32 max-w-(--radix-dropdown-menu-content-available-width) origin-(--radix-dropdown-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        {...props}
      >
        <IndicatorColumn value={indicators}>
          <HighlightGroup value={group}>{children}</HighlightGroup>
        </IndicatorColumn>
      </ScrollingSubContent>
    </DropdownMenuPrimitive.Portal>
  );
}

export {
  DropdownMenu,
  DropdownMenuPortal,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuItem,
  DropdownMenuCheckboxItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuMeta,
  DropdownMenuSub,
  DropdownMenuSubTrigger,
  DropdownMenuSubContent,
};
