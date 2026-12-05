import * as React from "react";
import { ContextMenu as ContextMenuPrimitive } from "radix-ui";
import { ContextMenuContent } from "@/components/ui/context-menu";
import { contextParts, MenuPartsProvider } from "@/components/ui/menu-parts";

/** How the Context Ring sits on the right-clicked record. */
export type ContextRing = "row" | "card" | "chip";

export type ContextMenuTargetProps = {
  /** The record element. It must accept a ref, data attributes and DOM handlers. */
  children: React.ReactElement;
  /**
   * The menu's rows, built only while it is open. Rows written against
   * `useMenuParts()` render here as ContextMenu rows and in a ⋯ menu as
   * DropdownMenu rows.
   */
  menu: () => React.ReactNode;
  /** The menu's accessible name, e.g. "T-UB617 actions". */
  label: string;
  /** How the Context Ring sits on the record. Default "row". */
  ring?: ContextRing;
  /** The record is already the selection (the open ticket, a checked row): no ring. */
  selected?: boolean;
  /** Reserve the indicator column: the top level holds a submenu, check or radio. */
  indicators?: boolean;
  /** No menu: right-click falls through to the global policy. */
  disabled?: boolean;
  onOpenChange?: (open: boolean) => void;
};

let openMenus = 0;
function markBodyOpen(open: boolean) {
  openMenus = Math.max(0, openMenus + (open ? 1 : -1));
  if (openMenus > 0) document.body.dataset.ctxOpen = "";
  else delete document.body.dataset.ctxOpen;
}

/** Shift+F10 or the ContextMenu key on a focused record opens its menu under it. */
function isContextMenuKey(event: React.KeyboardEvent) {
  return event.key === "ContextMenu" || (event.shiftKey && event.key === "F10");
}

/**
 * A record that opens a right-click menu (the one way every surface wires one):
 * right-click opens it at the pointer, Shift+F10 or the ContextMenu key opens
 * it under the focused record, and while it is open the record wears the
 * Context Ring (`data-ctx-target`) unless it is already the selection.
 */
export function ContextMenuTarget({
  children,
  menu,
  label,
  ring = "row",
  selected = false,
  indicators = false,
  disabled = false,
  onOpenChange,
}: ContextMenuTargetProps) {
  const [open, setOpen] = React.useState(false);
  const triggerRef = React.useRef<HTMLElement>(null);
  React.useEffect(() => {
    if (!open) return;
    markBodyOpen(true);
    return () => markBodyOpen(false);
  }, [open]);
  return (
    <ContextMenuPrimitive.Root
      onOpenChange={(next) => {
        setOpen(next);
        onOpenChange?.(next);
      }}
    >
      <ContextMenuPrimitive.Trigger
        asChild
        disabled={disabled}
        ref={triggerRef}
        data-ctx-target={open && !selected ? ring : undefined}
        onKeyDown={(event) => {
          if (disabled || !isContextMenuKey(event)) return;
          if (event.target !== event.currentTarget) return;
          event.preventDefault();
          event.stopPropagation();
          const box = event.currentTarget.getBoundingClientRect();
          event.currentTarget.dispatchEvent(
            new MouseEvent("contextmenu", {
              bubbles: true,
              cancelable: true,
              clientX: box.left,
              clientY: box.bottom,
            }),
          );
        }}
      >
        {children}
      </ContextMenuPrimitive.Trigger>
      {open && (
        <ContextMenuContent aria-label={label} indicators={indicators}>
          <MenuPartsProvider value={contextParts}>{menu()}</MenuPartsProvider>
        </ContextMenuContent>
      )}
    </ContextMenuPrimitive.Root>
  );
}
