import * as React from "react";
import { ContextMenu as ContextMenuPrimitive } from "radix-ui";
import { ContextMenu, ContextMenuContent } from "@/components/ui/context-menu";
import {
  keepMenuInWindow,
  placeBesideRow,
} from "@/components/ui/context-menu-anchor";
import { contextParts, MenuPartsProvider } from "@/components/ui/menu-parts";
import { useVisited } from "@/hooks/use-visited";
import {
  dropPressSelection,
  hasSelectionMenuHandler,
  isEditableTarget,
  openSelectionMenu,
  RECORD_ATTRIBUTE,
  routeContextMenu,
  selectedProse,
} from "@/lib/context-menu-policy";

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
  onCloseAutoFocus?: (event: Event) => void;
};

/** The synthetic contextmenu events the keyboard path dispatches (they skip the pointer policy). */
const fromKeyboard = new WeakSet<Event>();
/** A native contextmenu this soon after a keyboard open is the same gesture's echo. */
const KEY_ECHO_MS = 400;

/** Shift+F10 or the ContextMenu key on a focused record opens its menu under it. */
function isContextMenuKey(event: React.KeyboardEvent) {
  return event.key === "ContextMenu" || (event.shiftKey && event.key === "F10");
}

/** The menu's icons sit under the row's own leading icon: 5px inset + 8px row padding. */
const ICON_INSET = 13;

/** Opens (or moves) the menu of `record` at a point, as a keyboard gesture. */
function redispatch(record: HTMLElement, clientX: number, clientY: number) {
  const synthetic = new MouseEvent("contextmenu", {
    bubbles: true,
    cancelable: true,
    clientX,
    clientY,
  });
  fromKeyboard.add(synthetic);
  record.dispatchEvent(synthetic);
}

/** Rows are built lazily: a component only renders while the menu is mounted. */
function Rows({ menu }: { menu: () => React.ReactNode }) {
  return menu();
}

/**
 * A record that opens a right-click menu (the one way every surface wires one):
 * right-click opens it at the pointer, Shift+F10 or the ContextMenu key opens
 * it under the focused record, and while it is open the record wears the
 * Context Ring (`data-ctx-target`) unless it is already the selection.
 *
 * The record consults the right-click policy first: editable text, a
 * development Shift+Right-click and a read-only text selection never open the
 * record's menu (the first two keep the native menu, the last goes to the
 * selection menu). Rows mount while the menu is open or playing its exit.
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
  onCloseAutoFocus,
}: ContextMenuTargetProps) {
  const [open, setOpen] = React.useState(false);
  const opened = useVisited(open);
  const openedByKey = React.useRef(false);
  const keyOpenedAt = React.useRef(-Infinity);
  /** The record a keyboard open sits against, until the menu has been placed. */
  const keyAnchor = React.useRef<{
    record: HTMLElement;
    box: { top: number; bottom: number };
    x: number;
  } | null>(null);
  // Once the menu is mounted its height is known: if it would cover the row
  // it opens above instead (or on the roomier side, capped), by moving the
  // anchor before the first frame at its place.
  const placeMenu = React.useCallback((node: HTMLElement | null) => {
    const anchor = keyAnchor.current;
    if (!node || !anchor) return;
    keyAnchor.current = null;
    const height =
      node.scrollHeight + (node.offsetHeight - node.clientHeight) ||
      node.getBoundingClientRect().height;
    const placed = placeBesideRow(anchor.box, height, window.innerHeight);
    if (placed.y === anchor.box.bottom && placed.maxHeight === undefined)
      return;
    if (placed.maxHeight !== undefined) {
      node.style.maxHeight = `min(var(--radix-context-menu-content-available-height), ${placed.maxHeight}px)`;
    }
    redispatch(anchor.record, anchor.x, placed.y);
  }, []);
  return (
    <ContextMenu
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          openedByKey.current = false;
          // The key's native echo arrives while its menu is open; once it has
          // closed, the next right-click is the person's own.
          keyOpenedAt.current = -Infinity;
          keyAnchor.current = null;
        }
        onOpenChange?.(next);
      }}
    >
      <ContextMenuPrimitive.Trigger
        asChild
        disabled={disabled}
        {...(!disabled && { [RECORD_ATTRIBUTE]: "" })}
        data-ctx-target={open && !selected ? ring : undefined}
        // Radix opens (and prevents) in the bubble phase unless the event is
        // already prevented, so the routes that are not ours are settled here,
        // in capture, without touching the native menu.
        onContextMenuCapture={(event) => {
          if (disabled || fromKeyboard.has(event.nativeEvent)) return;
          if (performance.now() - keyOpenedAt.current < KEY_ECHO_MS) {
            event.preventDefault();
            event.stopPropagation();
            return;
          }
          const target = event.target instanceof Element ? event.target : null;
          const route = routeContextMenu({
            target,
            shiftKey: event.shiftKey,
            dev: import.meta.env.DEV,
            selectionText: hasSelectionMenuHandler()
              ? selectedProse(window.getSelection(), target)
              : "",
            record: true,
          });
          if (route.kind === "record") {
            dropPressSelection();
            return;
          }
          event.stopPropagation();
          if (route.kind === "selection") {
            event.preventDefault();
            openSelectionMenu(event.nativeEvent, route.text);
          }
        }}
        onContextMenu={keepMenuInWindow}
        onKeyDown={(event) => {
          if (disabled || !isContextMenuKey(event)) return;
          // Focus may sit on a control inside the record (a card's Open
          // button): the record's menu opens under that control. Text fields
          // keep the key; a nested record has already answered and stopped it.
          const focused =
            event.target instanceof HTMLElement
              ? event.target
              : event.currentTarget;
          if (focused !== event.currentTarget && isEditableTarget(focused))
            return;
          event.preventDefault();
          event.stopPropagation();
          const box = focused.getBoundingClientRect();
          const icon = focused.querySelector("svg")?.getBoundingClientRect();
          const x = icon ? icon.left - ICON_INSET : box.left;
          keyAnchor.current = {
            record: event.currentTarget,
            box: { top: box.top, bottom: box.bottom },
            x,
          };
          openedByKey.current = true;
          keyOpenedAt.current = performance.now();
          redispatch(event.currentTarget, x, box.bottom);
        }}
      >
        {children}
      </ContextMenuPrimitive.Trigger>
      {opened && (
        <ContextMenuContent
          ref={placeMenu}
          aria-label={label}
          indicators={indicators}
          {...(onCloseAutoFocus && { onCloseAutoFocus })}
          onOpenAutoFocus={(event) => {
            // From the keyboard the first row is ready; a pointer leaves focus on the menu.
            if (!openedByKey.current) return;
            event.preventDefault();
            const menu = event.target instanceof Element ? event.target : null;
            menu
              ?.querySelector<HTMLElement>(
                "[role^=menuitem]:not([data-disabled])",
              )
              ?.focus();
          }}
        >
          <MenuPartsProvider value={contextParts}>
            <Rows menu={menu} />
          </MenuPartsProvider>
        </ContextMenuContent>
      )}
    </ContextMenu>
  );
}
