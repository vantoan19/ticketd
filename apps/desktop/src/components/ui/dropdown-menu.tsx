import * as React from "react";
import { useClosingOverlayRef } from "@/components/ui/use-closing-overlay-ref";
import { cn } from "cn";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DropdownMenu as DropdownMenuPrimitive } from "radix-ui";
import { useOverlayBoundary } from "@/components/ui/overlay-boundary";
import { scrollHost } from "@/components/ui/scroll-host";
import { HighlightGroup } from "@/components/ui/highlight-group";
import { RowHighlight } from "@/components/ui/row-highlight";
import {
  PageHideCloseContext,
  useCloseOnPageHide,
  usePageHideCloseAutoFocus,
} from "./page-leave";
import { useMenuOpenFocus, useNarrowWindow } from "./menu-navigation";
import "./menu.css";

/** Whether this menu level reserves the indicator column on every row (see context-menu.tsx). */
const IndicatorColumn = React.createContext(false);
/** Room for the 14px indicator plus its 8px gap: keys and meta end 30px from the row edge. */
const reserve = "pr-7.5";
const collisionGutter = 16;
// The lower end of the standard dropdown width keeps destination labels legible.
const minimumDestinationWidth = 220;

type MenuLevel = {
  element: React.RefObject<HTMLDivElement | null>;
  setCovered: (covered: boolean) => void;
};
const MenuLevel = React.createContext<MenuLevel | null>(null);

function useMenuLevel(forwardedRef: React.Ref<HTMLDivElement> | undefined) {
  const element = React.useRef<HTMLDivElement>(null);
  const [covered, setCovered] = React.useState(false);
  const contentRef = useClosingOverlayRef(forwardedRef);
  const ref = React.useCallback(
    (node: HTMLDivElement | null) => {
      element.current = node;
      contentRef(node);
    },
    [contentRef],
  );
  const level = React.useMemo(() => ({ element, setCovered }), []);
  return { level, ref, covered };
}

function DropdownMenu({
  open: controlled,
  defaultOpen = false,
  onOpenChange,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Root>) {
  const {
    open,
    onOpenChange: change,
    consumePageHideClose,
  } = useCloseOnPageHide({ open: controlled, defaultOpen, onOpenChange });
  return (
    <PageHideCloseContext value={consumePageHideClose}>
      <DropdownMenuPrimitive.Root
        data-slot="dropdown-menu"
        open={open}
        onOpenChange={change}
        {...props}
      >
        {children}
      </DropdownMenuPrimitive.Root>
    </PageHideCloseContext>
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
  collisionPadding = collisionGutter,
  collisionBoundary,
  onCloseAutoFocus,
  indicators = false,
  rowRadius,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Content> & {
  /** Compact action groups can use the same corners as segmented controls. */
  rowRadius?: "segment";
  /** Reserve the indicator column: a row holds a submenu, check or radio. */
  indicators?: boolean;
}) {
  const { level, ref: contentRef, covered } = useMenuLevel(ref);
  const boundary = useOverlayBoundary();
  const handleCloseAutoFocus = usePageHideCloseAutoFocus(onCloseAutoFocus);
  const group = React.useId();
  return (
    <DropdownMenuPrimitive.Portal>
      <ScrollingContent
        layoutScroll
        ref={contentRef}
        data-slot="dropdown-menu-content"
        data-covered={covered ? "" : undefined}
        data-row-radius={rowRadius}
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        collisionBoundary={collisionBoundary ?? boundary}
        className={cn(
          "ui-menu z-50 max-h-(--radix-dropdown-menu-content-available-height) min-w-32 origin-(--radix-dropdown-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        {...props}
        onCloseAutoFocus={handleCloseAutoFocus}
      >
        <MenuLevel value={level}>
          <IndicatorColumn value={indicators}>
            <HighlightGroup value={group}>{children}</HighlightGroup>
          </IndicatorColumn>
        </MenuLevel>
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

type InPlaceMenu = {
  width: number;
  sideOffset: number;
  alignOffset: number;
};

const Submenu = React.createContext<{
  trigger: React.RefObject<HTMLDivElement | null>;
  close: () => void;
  renewOpenIntent: () => void;
  openFromTrigger: () => void;
  open: boolean;
  backLabel: string | undefined;
  placement: InPlaceMenu | undefined;
} | null>(null);

function DropdownMenuSub({
  open: controlled,
  defaultOpen = false,
  onOpenChange,
  children,
  narrowBackLabel,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Sub> & {
  /** Replace the parent when horizontal space is tight and label the Back row. */
  narrowBackLabel?: string;
}) {
  const [own, setOwn] = React.useState(defaultOpen);
  const trigger = React.useRef<HTMLDivElement>(null);
  const retiredHover = React.useRef(false);
  const open = controlled ?? own;
  const level = React.use(MenuLevel);
  const [boundary] = useOverlayBoundary();
  const narrow = useNarrowWindow();
  const [shortOnSpace, setShortOnSpace] = React.useState(false);
  const backLabel = narrow || shortOnSpace ? narrowBackLabel : undefined;
  const [placement, setPlacement] = React.useState<InPlaceMenu>();
  React.useEffect(() => {
    const anchor = trigger.current;
    const parent = level?.element.current;
    if (!narrowBackLabel || !anchor || !parent) return;
    const measure = () => {
      const row = anchor.getBoundingClientRect();
      const bounds = boundary?.getBoundingClientRect();
      const left = Math.max(0, bounds?.left ?? 0) + collisionGutter;
      const right =
        Math.min(window.innerWidth, bounds?.right ?? window.innerWidth) -
        collisionGutter;
      setShortOnSpace(
        row.width > 0 &&
          Math.max(row.left - left, right - row.right) <
            minimumDestinationWidth,
      );
    };
    measure();
    const observer =
      typeof ResizeObserver === "undefined"
        ? undefined
        : new ResizeObserver(measure);
    observer?.observe(parent);
    if (boundary) observer?.observe(boundary);
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [boundary, level, narrowBackLabel]);
  React.useLayoutEffect(() => {
    const parent = level?.element.current;
    const anchor = trigger.current;
    if (!open || !backLabel || !parent || !anchor) return;
    // Align the two panels by offsetting Radix from the opening row back to its menu.
    const place = () => {
      const menu = parent.getBoundingClientRect();
      const row = anchor.getBoundingClientRect();
      const rtl = parent.dir === "rtl";
      setPlacement({
        width: menu.width,
        sideOffset: rtl ? row.left - menu.right : menu.left - row.right,
        alignOffset: menu.top - row.top,
      });
    };
    place();
    level.setCovered(true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
      level.setCovered(false);
    };
  }, [backLabel, level, open]);
  function change(next: boolean) {
    // Radix's pointer timer can outlive closing a submenu that was clicked open.
    if (next === open || (next && retiredHover.current)) return;
    retiredHover.current = !next;
    if (controlled === undefined) setOwn(next);
    onOpenChange?.(next);
  }
  function openFromTrigger() {
    renewOpenIntent();
    change(true);
  }
  function close() {
    change(false);
    trigger.current?.focus();
  }
  function renewOpenIntent() {
    retiredHover.current = false;
  }
  return (
    <Submenu
      value={{
        trigger,
        close,
        renewOpenIntent,
        openFromTrigger,
        open,
        backLabel,
        placement,
      }}
    >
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
  onPointerLeave,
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
          event.key !== openArrow &&
          event.key !== "Enter" &&
          event.key !== " "
        )
          return;
        if (submenu?.backLabel) {
          // A rapid reopen can find the exiting panel still mounted and inert.
          // In narrow mode, direct focus through the Back row once it is ready.
          event.preventDefault();
          submenu.openFromTrigger();
        } else {
          submenu?.renewOpenIntent();
        }
      }}
      onPointerMove={(event) => {
        onPointerMove?.(event);
        // Replacing the whole panel requires an explicit click or key press.
        if (submenu?.backLabel) event.preventDefault();
        if (
          !event.defaultPrevented &&
          !props.disabled &&
          event.pointerType === "mouse"
        )
          submenu?.renewOpenIntent();
      }}
      onPointerLeave={(event) => {
        onPointerLeave?.(event);
        if (submenu?.backLabel) event.preventDefault();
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
  collisionPadding = collisionGutter,
  collisionBoundary,
  indicators = false,
  children,
  onEscapeKeyDown,
  onFocusOutside,
  onFocusCapture,
  style,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.SubContent> & {
  indicators?: boolean;
}) {
  const { level, ref: contentRef, covered } = useMenuLevel(ref);
  const boundary = useOverlayBoundary();
  const group = React.useId();
  const submenu = React.use(Submenu);
  const parentLevel = React.use(MenuLevel);
  const lastFocus = React.useRef<HTMLElement>(null);
  const backLabel = submenu?.backLabel;
  const placement = backLabel ? submenu?.placement : undefined;
  const focusProbe = useMenuOpenFocus(Boolean(backLabel && submenu?.open));
  return (
    <DropdownMenuPrimitive.Portal>
      <ScrollingSubContent
        layoutScroll
        ref={contentRef}
        data-slot="dropdown-menu-sub-content"
        data-narrow={backLabel ? "" : undefined}
        data-covered={covered ? "" : undefined}
        onEscapeKeyDown={(event) => {
          onEscapeKeyDown?.(event);
          if (!submenu || event.defaultPrevented) return;
          // Radix's default Escape closes the entire menu chain.
          event.preventDefault();
          submenu.close();
        }}
        onFocusCapture={(event) => {
          onFocusCapture?.(event);
          if (backLabel) lastFocus.current = event.target;
        }}
        onFocusOutside={(event) => {
          onFocusOutside?.(event);
          if (
            !backLabel ||
            event.defaultPrevented ||
            !(event.target instanceof Node) ||
            event.target === submenu?.trigger.current ||
            !parentLevel?.element.current?.contains(event.target)
          )
            return;
          // Moving the panel from under a resting pointer can make Radix try
          // to focus the old level on pointer leave.
          event.preventDefault();
          lastFocus.current?.focus({ preventScroll: true });
        }}
        collisionPadding={collisionPadding}
        collisionBoundary={collisionBoundary ?? boundary}
        className={cn(
          "ui-menu z-50 max-h-(--radix-dropdown-menu-content-available-height) min-w-32 max-w-(--radix-dropdown-menu-content-available-width) origin-(--radix-dropdown-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        {...props}
        {...(placement && {
          sideOffset: placement.sideOffset,
          alignOffset: placement.alignOffset,
          sticky: "always",
        })}
        style={placement ? { ...style, width: placement.width } : style}
      >
        <MenuLevel value={level}>
          <IndicatorColumn value={indicators}>
            <HighlightGroup value={group}>
              {backLabel && submenu && (
                <>
                  <DropdownMenuItem
                    data-back=""
                    aria-label={`Back to ${backLabel}`}
                    onSelect={(event) => {
                      event.preventDefault();
                      submenu.close();
                    }}
                  >
                    <DesktopIcon name="ChevronLeft" size={14} />
                    {backLabel}
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <span ref={focusProbe} hidden />
                </>
              )}
              {children}
            </HighlightGroup>
          </IndicatorColumn>
        </MenuLevel>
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
