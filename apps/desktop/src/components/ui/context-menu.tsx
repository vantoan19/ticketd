// The right-click menu (DESIGN.md section 11): Radix ContextMenu dressed like
// DropdownMenu (Paper & Dot), reusing the dropdown row slots so rows share every
// rule in styles.css. One fixed column grid lines up every row:
//   [14px icon] 8 [label ........] [key | meta] 8 [14px indicator]
// A level that holds any submenu, check or radio reserves the indicator column
// on every row (`indicators`), so keys and meta end at the same x and chevrons
// and checks share the last column.
import * as React from "react";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { useClosingOverlayRef } from "@/components/ui/use-closing-overlay-ref";
import { cn } from "cn";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ContextMenu as ContextMenuPrimitive } from "radix-ui";
import { useOverlayBoundary } from "@/components/ui/overlay-boundary";
import { scrollHost } from "@/components/ui/scroll-host";
import { HighlightGroup } from "@/components/ui/highlight-group";
import { RowHighlight } from "@/components/ui/row-highlight";
import { useOnPageHide } from "@/components/layout/page-leave";
import "./context-menu.css";
import "./menu.css";

const ScrollingContent = scrollHost(ContextMenuPrimitive.Content);
const ScrollingSubContent = scrollHost(ContextMenuPrimitive.SubContent);

/** Whether this menu level reserves the indicator column on every row. */
const IndicatorColumn = React.createContext(false);

const row =
  "relative flex min-h-8 cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none focus:text-accent-foreground data-[disabled]:pointer-events-none data-[disabled]:text-(--disabled-foreground) [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5 [&_svg:not([class*='text-'])]:text-muted-foreground";
/** Room for the 14px indicator plus its 8px gap: keys and meta end 30px from the row edge. */
const reserve = "pr-7.5";
const indicator =
  "pointer-events-none absolute top-1/2 right-2 flex size-3.5 -translate-y-1/2 items-center justify-center";

/** How many right-click menus are open; `body[data-ctx-open]` while any is. */
let openMenus = 0;
function markBodyOpen(open: boolean) {
  openMenus = Math.max(0, openMenus + (open ? 1 : -1));
  if (openMenus > 0) document.body.dataset.ctxOpen = "";
  else delete document.body.dataset.ctxOpen;
}

/**
 * Below this window width a submenu opens in place of its menu, under a back
 * row, so nothing overlaps or leaves the window (drawn on the narrow boards).
 */
export const NARROW_MENU_WIDTH = 560;
function subscribeResize(notify: () => void) {
  window.addEventListener("resize", notify);
  return () => window.removeEventListener("resize", notify);
}
function useNarrowWindow() {
  return React.useSyncExternalStore(
    subscribeResize,
    () => window.innerWidth < NARROW_MENU_WIDTH,
    () => false,
  );
}

/** What a submenu needs from the level that holds it. */
type Level = {
  narrow: boolean;
  element: React.RefObject<HTMLElement | null>;
  /** Fade the level out while a submenu stands in its place. */
  setCovered: (covered: boolean) => void;
};
const LevelContext = React.createContext<Level | null>(null);

/** One menu level: its element, narrow mode and whether a submenu covers it. */
function useLevel<T extends HTMLElement>(
  forwardedRef: React.Ref<T> | undefined,
) {
  const narrow = useNarrowWindow();
  const element = React.useRef<HTMLElement | null>(null);
  const [covered, setCovered] = React.useState(false);
  const contentRef = useClosingOverlayRef<T>(forwardedRef);
  const ref = React.useCallback(
    (node: T | null) => {
      element.current = node;
      contentRef(node);
    },
    [contentRef],
  );
  const level = React.useMemo(
    () => ({ narrow, element, setCovered }),
    [narrow],
  );
  return { level, ref, covered };
}

/** Consumes the flag set when a menu closes because its enclosing page hid. */
const ConsumePageHideClose = React.createContext<(() => boolean) | null>(null);

/**
 * The right-click menu root. While open it sets `body[data-ctx-open]` (the
 * floating Add to chat bar steps aside), cleared on close and on unmount.
 * Closes immediately if its enclosing kept page hides or switches away.
 */
function ContextMenu({
  open: controlled,
  onOpenChange,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Root>) {
  const [own, setOwn] = React.useState(false);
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
  React.useEffect(() => {
    if (!open) return;
    markBodyOpen(true);
    return () => markBodyOpen(false);
  }, [open]);
  return (
    <ConsumePageHideClose value={consumePageHideClose}>
      <ContextMenuPrimitive.Root
        data-slot="context-menu"
        open={open}
        onOpenChange={change}
        {...props}
      >
        {children}
      </ContextMenuPrimitive.Root>
    </ConsumePageHideClose>
  );
}

/**
 * A right-click menu (Paper & Dot): 256px wide (context-menu.css), the window's
 * height less 16px clearance, rows on one column grid. Set `indicators` when a
 * row holds a submenu, check or radio. Its rows mount only while it is open or
 * closing, so a page of ContextMenuTargets stays cheap.
 */
function ContextMenuContent(props: ContentProps) {
  return (
    <ContextMenuPrimitive.Portal>
      <MenuLevel {...props} />
    </ContextMenuPrimitive.Portal>
  );
}

type ContentProps = React.ComponentProps<
  typeof ContextMenuPrimitive.Content
> & {
  indicators?: boolean;
  /**
   * Runs when the menu takes focus on open (Radix accepts it but does not
   * type it); `preventDefault()` keeps focus off the menu so you can place it.
   */
  onOpenAutoFocus?: (event: Event) => void;
};

function MenuLevel({
  className,
  ref,
  collisionPadding = 16,
  collisionBoundary,
  onCloseAutoFocus,
  indicators = false,
  children,
  ...props
}: ContentProps) {
  const { level, ref: contentRef, covered } = useLevel(ref);
  const boundary = useOverlayBoundary();
  const consumePageHideClose = React.useContext(ConsumePageHideClose);
  const group = React.useId();
  return (
    <ScrollingContent
      layoutScroll
      ref={contentRef}
      data-slot="context-menu-content"
      data-covered={covered ? "" : undefined}
      collisionPadding={collisionPadding}
      collisionBoundary={collisionBoundary ?? boundary}
      className={cn(
        "ui-menu z-50 origin-(--radix-context-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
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
      <LevelContext value={level}>
        <IndicatorColumn value={indicators}>
          <HighlightGroup value={group}>{children}</HighlightGroup>
        </IndicatorColumn>
      </LevelContext>
    </ScrollingContent>
  );
}

function ContextMenuItem({
  className,
  variant = "default",
  reason,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Item> & {
  variant?: "default" | "destructive";
  reason?: React.ReactNode;
}) {
  const reasonId = React.useId();
  const reserved = React.use(IndicatorColumn);
  return (
    <ContextMenuPrimitive.Item
      data-slot="dropdown-menu-item"
      data-variant={variant}
      data-reason={reason ? "" : undefined}
      {...(reason && { "aria-describedby": reasonId })}
      className={cn(
        row,
        reserved && reserve,
        "data-[variant=destructive]:text-destructive data-[variant=destructive]:focus:text-destructive",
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
      <RowHighlight />
    </ContextMenuPrimitive.Item>
  );
}

/** A choice that toggles (tags) and keeps the menu open unless `keepOpen` is false. */
function ContextMenuCheckboxItem({
  className,
  children,
  checked,
  onSelect,
  keepOpen = true,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.CheckboxItem> & {
  /** Set false where checking the row should also close the menu. */
  keepOpen?: boolean;
}) {
  return (
    <ContextMenuPrimitive.CheckboxItem
      data-slot="dropdown-menu-checkbox-item"
      className={cn(row, reserve, className)}
      checked={checked}
      onSelect={(event) => {
        onSelect?.(event);
        if (keepOpen) event.preventDefault();
      }}
      {...props}
    >
      {children}
      <span data-slot="dropdown-menu-check" className={indicator}>
        <ContextMenuPrimitive.ItemIndicator>
          <DesktopIcon name="Check" size={14} />
        </ContextMenuPrimitive.ItemIndicator>
      </span>
      <RowHighlight />
    </ContextMenuPrimitive.CheckboxItem>
  );
}

function ContextMenuRadioGroup(
  props: React.ComponentProps<typeof ContextMenuPrimitive.RadioGroup>,
) {
  return <ContextMenuPrimitive.RadioGroup {...props} />;
}

/** One value of a single choice (status, project, Plan); the current one is checked. */
function ContextMenuRadioItem({
  className,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.RadioItem>) {
  return (
    <ContextMenuPrimitive.RadioItem
      data-slot="dropdown-menu-radio-item"
      className={cn(row, reserve, className)}
      {...props}
    >
      {children}
      <span data-slot="dropdown-menu-check" className={indicator}>
        <ContextMenuPrimitive.ItemIndicator>
          <DesktopIcon name="Check" size={14} />
        </ContextMenuPrimitive.ItemIndicator>
      </span>
      <RowHighlight />
    </ContextMenuPrimitive.RadioItem>
  );
}

/** A section label: 12/16 muted, its text on the label column. */
function ContextMenuLabel({
  className,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Label>) {
  return (
    <ContextMenuPrimitive.Label
      data-slot="dropdown-menu-label"
      className={cn(
        "pt-1.5 pr-2 pb-1 pl-7.5 text-xs/4 text-muted-foreground",
        className,
      )}
      {...props}
    />
  );
}

function ContextMenuSeparator({
  className,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Separator>) {
  return (
    <ContextMenuPrimitive.Separator
      data-slot="dropdown-menu-separator"
      className={cn("my-1 h-px", className)}
      {...props}
    />
  );
}

/** A registered key: quiet, medium weight, right-aligned in the key column. */
function ContextMenuShortcut({
  className,
  ...props
}: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="dropdown-menu-shortcut"
      aria-hidden
      className={cn(
        "ml-auto shrink-0 pl-3 text-xs font-medium tracking-normal tabular-nums text-(--disabled-foreground)",
        className,
      )}
      {...props}
    />
  );
}

/** A value beside the label (a time, “2 of 3”): caption size, sans, in the key column. */
function ContextMenuMeta({
  className,
  ...props
}: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="context-menu-meta"
      className={cn(
        "ml-auto shrink-0 pl-3 text-xs tabular-nums text-muted-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** A submenu's link to its trigger and, in narrow windows, where it stands in. */
type SubState = {
  narrow: boolean;
  setTrigger: (node: HTMLElement | null) => void;
  /** The trigger's label, for the back row. */
  label: string;
  /** Narrow only: offsets that lay the submenu over its parent level. */
  place: { sideOffset: number; alignOffset: number };
  close: () => void;
};
const SubContext = React.createContext<SubState | null>(null);

/** A trigger's label without its icon, key, value or chevron. */
function labelOf(trigger: HTMLElement | null) {
  if (!trigger) return "";
  const copy = trigger.cloneNode(true) as HTMLElement;
  copy
    .querySelectorAll(
      'svg, [data-slot="dropdown-menu-shortcut"], [data-slot="context-menu-meta"]',
    )
    .forEach((node) => node.remove());
  return copy.textContent?.trim() ?? "";
}

/**
 * A submenu. Beside its menu it opens as Radix does; in a window narrower than
 * `NARROW_MENU_WIDTH` it opens over its menu, in the same place, under a back
 * row (`‹ Status`), and only on click, Enter or ArrowRight, never on hover.
 */
function ContextMenuSub({
  open: controlled,
  onOpenChange,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Sub>) {
  const level = React.use(LevelContext);
  const narrow = level?.narrow ?? false;
  const trigger = React.useRef<HTMLElement | null>(null);
  const [own, setOwn] = React.useState(false);
  const [state, setState] = React.useState({
    label: "",
    place: { sideOffset: 0, alignOffset: 0 },
  });
  const open = controlled ?? own;
  const change = (next: boolean) => {
    if (next && narrow) {
      const parent = level?.element.current?.getBoundingClientRect();
      const row = trigger.current?.getBoundingClientRect();
      setState({
        label: labelOf(trigger.current),
        place: {
          sideOffset: parent && row ? parent.left - row.right : 0,
          alignOffset: parent && row ? parent.top - row.top : 0,
        },
      });
    }
    level?.setCovered(next && narrow);
    setOwn(next);
    onOpenChange?.(next);
  };
  React.useLayoutEffect(() => {
    if (!open) return;
    level?.setCovered(narrow);
    return () => level?.setCovered(false);
  }, [level, narrow, open]);
  const setTrigger = React.useCallback((node: HTMLElement | null) => {
    trigger.current = node;
  }, []);
  const close = () => {
    change(false);
    trigger.current?.focus();
  };
  const value = { narrow, setTrigger, close, ...state };
  return (
    <SubContext value={value}>
      <ContextMenuPrimitive.Sub
        data-slot="context-menu-sub"
        open={open}
        onOpenChange={change}
        {...props}
      >
        {children}
      </ContextMenuPrimitive.Sub>
    </SubContext>
  );
}

function ContextMenuSubTrigger({
  className,
  children,
  ref,
  onPointerMove,
  onPointerLeave,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.SubTrigger>) {
  const sub = React.use(SubContext);
  const setTrigger = sub?.setTrigger;
  const setRef = React.useCallback(
    (node: HTMLDivElement | null) => {
      setTrigger?.(node);
      if (typeof ref === "function") ref(node);
      else if (ref) ref.current = node;
    },
    [ref, setTrigger],
  );
  const narrow = sub?.narrow ?? false;
  return (
    <ContextMenuPrimitive.SubTrigger
      data-slot="dropdown-menu-sub-trigger"
      ref={setRef}
      className={cn(
        row,
        reserve,
        "data-[state=open]:bg-accent data-[state=open]:text-accent-foreground",
        className,
      )}
      // Narrow: the submenu stands in for its menu, so hover must not open it.
      onPointerMove={(event) => {
        onPointerMove?.(event);
        if (narrow) event.preventDefault();
      }}
      onPointerLeave={(event) => {
        onPointerLeave?.(event);
        if (narrow) event.preventDefault();
      }}
      {...props}
    >
      {children}
      <DesktopIcon name="ChevronRight" size={14} className={indicator} />
      <RowHighlight />
    </ContextMenuPrimitive.SubTrigger>
  );
}

/**
 * On open in narrow mode, focus the current choice (a checked radio or
 * checkbox), else the back row. Radix's own open focus (it moves focus to the
 * content, whose roving focus group hands it to the first row, the back row)
 * runs in a parent effect after this component's, and Radix places its
 * `onOpenAutoFocus` after any prop, so it cannot be replaced: this waits a
 * microtask, until every mount effect has run, then takes focus. Focusing a
 * row marks it `data-highlighted`, which RowHighlight fills.
 */
function FocusOnOpen() {
  const probe = React.useRef<HTMLSpanElement>(null);
  React.useEffect(() => {
    const menu = probe.current?.closest<HTMLElement>('[role="menu"]');
    let live = true;
    queueMicrotask(() => {
      if (!live || !menu?.isConnected) return;
      const current = menu.querySelector<HTMLElement>(
        '[role="menuitemradio"][aria-checked="true"], [role="menuitemcheckbox"][aria-checked="true"]',
      );
      (current ?? menu.querySelector<HTMLElement>("[data-back]"))?.focus({
        preventScroll: true,
      });
      current?.scrollIntoView?.({ block: "nearest" });
    });
    return () => {
      live = false;
    };
  }, []);
  return <span ref={probe} hidden />;
}

type SubContentProps = React.ComponentProps<
  typeof ContextMenuPrimitive.SubContent
> & {
  indicators?: boolean;
  /** The back row's text in narrow windows. Default: the trigger's label. */
  backLabel?: string;
};

function ContextMenuSubContent(props: SubContentProps) {
  return (
    <ContextMenuPrimitive.Portal>
      <SubMenuLevel {...props} />
    </ContextMenuPrimitive.Portal>
  );
}

function SubMenuLevel({
  className,
  ref,
  collisionPadding = 16,
  collisionBoundary,
  indicators = false,
  backLabel,
  children,
  onEscapeKeyDown,
  ...props
}: SubContentProps) {
  const sub = React.use(SubContext);
  const { level, ref: contentRef, covered } = useLevel(ref);
  const boundary = useOverlayBoundary();
  const group = React.useId();
  const narrow = sub?.narrow ?? false;
  const label = backLabel ?? sub?.label ?? "";
  return (
    <ScrollingSubContent
      layoutScroll
      ref={contentRef}
      data-slot="context-menu-sub-content"
      onEscapeKeyDown={(event) => {
        onEscapeKeyDown?.(event);
        if (!sub || event.defaultPrevented) return;
        // Match the Back row: dismiss this level and return to its opener.
        event.preventDefault();
        sub.close();
      }}
      data-narrow={narrow ? "" : undefined}
      data-covered={covered ? "" : undefined}
      // Never past the window edge: when there is no room beside its row,
      // the submenu slides back over the menu rather than being cut off.
      sticky="always"
      collisionPadding={collisionPadding}
      collisionBoundary={collisionBoundary ?? boundary}
      {...(narrow && sub && sub.place)}
      className={cn(
        "ui-menu z-50 origin-(--radix-context-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
        className,
      )}
      {...props}
    >
      <LevelContext value={level}>
        <IndicatorColumn value={indicators}>
          <HighlightGroup value={group}>
            {narrow && sub && (
              <>
                <ContextMenuPrimitive.Item
                  data-slot="dropdown-menu-item"
                  data-back=""
                  aria-label={`Back to ${label}`}
                  className={cn(row, indicators && reserve)}
                  onSelect={(event) => {
                    event.preventDefault();
                    sub.close();
                  }}
                >
                  <DesktopIcon name="ChevronLeft" size={14} />
                  {label}
                  <RowHighlight />
                </ContextMenuPrimitive.Item>
                <ContextMenuSeparator />
                <FocusOnOpen />
              </>
            )}
            {children}
          </HighlightGroup>
        </IndicatorColumn>
      </LevelContext>
    </ScrollingSubContent>
  );
}

export {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuCheckboxItem,
  ContextMenuRadioGroup,
  ContextMenuRadioItem,
  ContextMenuLabel,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuMeta,
  ContextMenuSub,
  ContextMenuSubTrigger,
  ContextMenuSubContent,
};
