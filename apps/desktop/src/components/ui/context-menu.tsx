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
import { CheckIcon, ChevronRightIcon } from "lucide-react";
import { ContextMenu as ContextMenuPrimitive } from "radix-ui";
import { useOverlayBoundary } from "@/components/ui/overlay-boundary";
import { scrollHost } from "@/components/ui/scroll-host";
import { HighlightGroup } from "@/components/ui/highlight-group";
import { RowHighlight } from "@/components/ui/row-highlight";
import "./context-menu.css";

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

function ContextMenu(
  props: React.ComponentProps<typeof ContextMenuPrimitive.Root>,
) {
  return <ContextMenuPrimitive.Root data-slot="context-menu" {...props} />;
}

function ContextMenuTrigger(
  props: React.ComponentProps<typeof ContextMenuPrimitive.Trigger>,
) {
  return (
    <ContextMenuPrimitive.Trigger data-slot="context-menu-trigger" {...props} />
  );
}

function ContextMenuContent({
  className,
  ref,
  collisionPadding = 16,
  collisionBoundary,
  onCloseAutoFocus,
  indicators = false,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Content> & {
  indicators?: boolean;
}) {
  const contentRef = useClosingOverlayRef(ref);
  const boundary = useOverlayBoundary();
  const group = React.useId();
  return (
    <ContextMenuPrimitive.Portal>
      <ScrollingContent
        layoutScroll
        ref={contentRef}
        data-slot="context-menu-content"
        collisionPadding={collisionPadding}
        collisionBoundary={collisionBoundary ?? boundary}
        className={cn(
          "ui-menu z-50 origin-(--radix-context-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        {...props}
        onCloseAutoFocus={(event) => {
          onCloseAutoFocus?.(event);
          if (!event.defaultPrevented) preserveNewerFocus(event);
        }}
      >
        <IndicatorColumn value={indicators}>
          <HighlightGroup value={group}>{children}</HighlightGroup>
        </IndicatorColumn>
      </ScrollingContent>
    </ContextMenuPrimitive.Portal>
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

/** A choice that toggles (tags) and keeps the menu open. */
function ContextMenuCheckboxItem({
  className,
  children,
  checked,
  onSelect,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.CheckboxItem>) {
  return (
    <ContextMenuPrimitive.CheckboxItem
      data-slot="dropdown-menu-checkbox-item"
      className={cn(row, reserve, className)}
      checked={checked}
      onSelect={(event) => {
        onSelect?.(event);
        event.preventDefault();
      }}
      {...props}
    >
      {children}
      <span data-slot="dropdown-menu-check" className={indicator}>
        <ContextMenuPrimitive.ItemIndicator>
          <CheckIcon className="size-3.5 text-foreground" />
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
          <CheckIcon className="size-3.5 text-foreground" />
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

/** A registered key: quiet mono, right-aligned in the key column. */
function ContextMenuShortcut({
  className,
  ...props
}: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="dropdown-menu-shortcut"
      aria-hidden
      className={cn(
        "ml-auto shrink-0 pl-3 font-mono text-xs tracking-normal tabular-nums text-(--disabled-foreground)",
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

const ContextMenuSub = ContextMenuPrimitive.Sub;

function ContextMenuSubTrigger({
  className,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.SubTrigger>) {
  return (
    <ContextMenuPrimitive.SubTrigger
      data-slot="dropdown-menu-sub-trigger"
      className={cn(
        row,
        reserve,
        "data-[state=open]:bg-accent data-[state=open]:text-accent-foreground",
        className,
      )}
      {...props}
    >
      {children}
      <ChevronRightIcon className={cn(indicator, "size-3.5")} />
      <RowHighlight />
    </ContextMenuPrimitive.SubTrigger>
  );
}

function ContextMenuSubContent({
  className,
  ref,
  collisionPadding = 16,
  collisionBoundary,
  indicators = false,
  children,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.SubContent> & {
  indicators?: boolean;
}) {
  const contentRef = useClosingOverlayRef(ref);
  const boundary = useOverlayBoundary();
  const group = React.useId();
  return (
    <ContextMenuPrimitive.Portal>
      <ScrollingSubContent
        layoutScroll
        ref={contentRef}
        data-slot="context-menu-sub-content"
        // Never past the window edge: when there is no room beside its row,
        // the submenu slides back over the menu rather than being cut off.
        sticky="always"
        collisionPadding={collisionPadding}
        collisionBoundary={collisionBoundary ?? boundary}
        className={cn(
          "ui-menu z-50 origin-(--radix-context-menu-content-transform-origin) overflow-x-hidden overflow-y-auto",
          className,
        )}
        {...props}
      >
        <IndicatorColumn value={indicators}>
          <HighlightGroup value={group}>{children}</HighlightGroup>
        </IndicatorColumn>
      </ScrollingSubContent>
    </ContextMenuPrimitive.Portal>
  );
}

export {
  ContextMenu,
  ContextMenuTrigger,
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
