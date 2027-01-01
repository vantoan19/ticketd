import * as React from "react";
import { createPortal, flushSync } from "react-dom";
import {
  dropPressSelection,
  hasSelectionMenuHandler,
  isEditableTarget,
  openSelectionMenu,
  RECORD_ATTRIBUTE,
  routeContextMenu,
  selectedProse,
} from "@/lib/context-menu-policy";
import {
  getSyncContextMenuRuntime,
  loadContextMenuRuntime,
  type ContextMenuRuntime,
} from "./context-menu-runtime";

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
  /** Mount the Radix menu immediately when already loaded (used by already-lazy hosts). */
  eager?: boolean;
  /** Optional async preload (e.g. lazy menu chunk) awaited before opening; return void when already loaded. */
  preload?: () => Promise<unknown> | void;
  onOpenChange?: (open: boolean) => void;
  onCloseAutoFocus?: (event: Event) => void;
};

/** Monotonic open sequence so stale async opens abort if superseded or dismissed. */
let latestOpenSeq = 0;
let pendingLoads = 0;

function cancelPendingOpen() {
  latestOpenSeq += 1;
}

function trackPendingLoad(): () => void {
  if (typeof document === "undefined") return () => {};
  if (pendingLoads === 0) {
    document.addEventListener("pointerdown", cancelPendingOpen, true);
    document.addEventListener("keydown", cancelPendingOpen, true);
  }
  pendingLoads += 1;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    pendingLoads = Math.max(0, pendingLoads - 1);
    if (pendingLoads === 0) {
      document.removeEventListener("pointerdown", cancelPendingOpen, true);
      document.removeEventListener("keydown", cancelPendingOpen, true);
    }
  };
}

/** The synthetic contextmenu events the keyboard path dispatches (they skip the pointer policy). */
const fromKeyboard = new WeakSet<Event>();
/** Synthetic contextmenu events forwarded to the hidden Radix trigger (ignored by ancestor targets). */
const internalTriggerEvents = new WeakSet<Event>();

/**
 * A dialog opened from inside a record is drawn elsewhere, but React still
 * passes its events up through the record, whose menu it is not.
 */
const drawnElsewhere = (event: React.SyntheticEvent<Element>) =>
  !event.currentTarget.contains(event.target as Node);

/** A native contextmenu this soon after a keyboard open is the same gesture's echo. */
const KEY_ECHO_MS = 400;
/** Every right-click menu's width (context-menu.css) and its window clearance. */
const MENU_WIDTH = 256;
const MENU_EDGE = 16;

function clampMenuX(clientX: number): number {
  const lastFit = window.innerWidth - MENU_EDGE - MENU_WIDTH;
  if (clientX <= lastFit || clientX - MENU_WIDTH >= MENU_EDGE) return clientX;
  return Math.max(MENU_EDGE, lastFit);
}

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

function dispatchToHiddenTrigger(
  trigger: HTMLElement,
  clientX: number,
  clientY: number,
) {
  const synthetic = new MouseEvent("contextmenu", {
    bubbles: true,
    cancelable: true,
    clientX,
    clientY,
  });
  internalTriggerEvents.add(synthetic);
  trigger.dispatchEvent(synthetic);
}

/** Rows are built lazily: a component only renders while the menu is mounted. */
function Rows({ menu }: { menu: () => React.ReactNode }) {
  return menu();
}

type TargetChildProps = {
  onContextMenuCapture?: React.MouseEventHandler<HTMLElement> | undefined;
  onContextMenu?: React.MouseEventHandler<HTMLElement> | undefined;
  onKeyDown?: React.KeyboardEventHandler<HTMLElement> | undefined;
  [RECORD_ATTRIBUTE]?: string | undefined;
  "data-ctx-target"?: ContextRing | undefined;
  "data-state"?: "open" | "closed" | undefined;
};

function MountedContextMenu({
  runtime,
  triggerRef,
  placeMenu,
  label,
  indicators,
  menu,
  openedByKey,
  onOpenChange,
  onCloseAutoFocus,
}: {
  runtime: ContextMenuRuntime;
  triggerRef: React.RefObject<HTMLSpanElement | null>;
  placeMenu: (node: HTMLElement | null) => void;
  label: string;
  indicators: boolean;
  menu: () => React.ReactNode;
  openedByKey: React.RefObject<boolean>;
  onOpenChange: (open: boolean) => void;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  const {
    ContextMenu,
    ContextMenuTrigger,
    ContextMenuContent,
    contextParts,
    MenuPartsProvider,
  } = runtime;
  return (
    <span
      hidden
      onContextMenu={(event) => {
        event.stopPropagation();
        event.nativeEvent.stopPropagation();
      }}
    >
      <ContextMenu onOpenChange={onOpenChange}>
        <ContextMenuTrigger asChild>
          <span ref={triggerRef} />
        </ContextMenuTrigger>
        <ContextMenuContent
          ref={placeMenu}
          aria-label={label}
          indicators={indicators}
          {...(onCloseAutoFocus && { onCloseAutoFocus })}
          onOpenAutoFocus={(event) => {
            // From the keyboard the first row is ready; a pointer leaves focus on the menu.
            if (!openedByKey.current) return;
            event.preventDefault();
            const menuNode =
              event.target instanceof Element ? event.target : null;
            menuNode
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
      </ContextMenu>
    </span>
  );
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
 * selection menu). Radix ContextMenu mounts lazily only on first open, so
 * idle rows and cards register zero global listeners.
 */
export function ContextMenuTarget({
  children,
  menu,
  label,
  ring = "row",
  selected = false,
  indicators = false,
  disabled = false,
  eager = false,
  preload,
  onOpenChange,
  onCloseAutoFocus,
}: ContextMenuTargetProps) {
  const [open, setOpen] = React.useState(false);
  const [runtime, setRuntime] = React.useState<ContextMenuRuntime | null>(() =>
    eager ? getSyncContextMenuRuntime() : null,
  );
  const hiddenTrigger = React.useRef<HTMLSpanElement | null>(null);
  const pendingPoint = React.useRef<{
    x: number;
    y: number;
    seq: number;
  } | null>(null);
  const alive = React.useRef(true);
  const openedByKey = React.useRef(false);
  const keyOpenedAt = React.useRef(-Infinity);
  /** The record a keyboard open sits against, until the menu has been placed. */
  const keyAnchor = React.useRef<{
    record: HTMLElement;
    box: { top: number; bottom: number };
    x: number;
  } | null>(null);

  React.useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  React.useLayoutEffect(() => {
    if (!runtime || !pendingPoint.current || !hiddenTrigger.current) return;
    const point = pendingPoint.current;
    pendingPoint.current = null;
    if (point.seq !== latestOpenSeq) return;
    dispatchToHiddenTrigger(hiddenTrigger.current, point.x, point.y);
  }, [runtime]);

  // Once the menu is mounted its height is known: if it would cover the row
  // it opens above instead (or on the roomier side, capped), by moving the
  // anchor before the first frame at its place.
  const placeMenu = React.useCallback((node: HTMLElement | null) => {
    const anchor = keyAnchor.current;
    const rt = getSyncContextMenuRuntime();
    if (!node || !anchor || !rt) return;
    keyAnchor.current = null;
    const height =
      node.scrollHeight + (node.offsetHeight - node.clientHeight) ||
      node.getBoundingClientRect().height;
    const placed = rt.placeBesideRow(anchor.box, height, window.innerHeight);
    if (placed.y === anchor.box.bottom && placed.maxHeight === undefined)
      return;
    if (placed.maxHeight !== undefined) {
      node.style.maxHeight = `min(var(--radix-context-menu-content-available-height), ${placed.maxHeight}px)`;
    }
    redispatch(anchor.record, anchor.x, placed.y);
  }, []);

  const handleOpenChange = React.useCallback(
    (next: boolean) => {
      setOpen(next);
      if (!next) {
        openedByKey.current = false;
        // The key's native echo arrives while its menu is open; once it has
        // closed, the next right-click is the person's own.
        keyOpenedAt.current = -Infinity;
        keyAnchor.current = null;
      }
      onOpenChange?.(next);
    },
    [onOpenChange],
  );

  const openAt = (clientX: number, clientY: number) => {
    const x = clampMenuX(clientX);
    const seq = ++latestOpenSeq;
    const pendingPreload = preload?.();
    if (hiddenTrigger.current && !pendingPreload) {
      dispatchToHiddenTrigger(hiddenTrigger.current, x, clientY);
      return;
    }
    const syncRuntime = getSyncContextMenuRuntime();
    if (syncRuntime && !pendingPreload) {
      pendingPoint.current = { x, y: clientY, seq };
      flushSync(() => {
        setRuntime(syncRuntime);
      });
      return;
    }
    const stopTracking = trackPendingLoad();
    pendingPoint.current = { x, y: clientY, seq };
    void Promise.all([
      syncRuntime ? Promise.resolve(syncRuntime) : loadContextMenuRuntime(),
      pendingPreload,
    ])
      .then(([rt]) => {
        if (!alive.current || seq !== latestOpenSeq) {
          if (pendingPoint.current?.seq === seq) {
            pendingPoint.current = null;
            openedByKey.current = false;
            keyAnchor.current = null;
          }
          return;
        }
        if (hiddenTrigger.current) {
          pendingPoint.current = null;
          dispatchToHiddenTrigger(hiddenTrigger.current, x, clientY);
          return;
        }
        setRuntime(rt);
      })
      .catch(() => {
        if (pendingPoint.current?.seq === seq) {
          pendingPoint.current = null;
          openedByKey.current = false;
          keyAnchor.current = null;
        }
      })
      .finally(stopTracking);
  };

  const child = children as React.ReactElement<TargetChildProps>;
  const childProps = child.props;

  const targetElement = React.cloneElement(child, {
    ...(!disabled && { [RECORD_ATTRIBUTE]: "" }),
    "data-ctx-target": open && !selected ? ring : undefined,
    "data-state": open ? "open" : "closed",
    onContextMenuCapture: (event) => {
      if (internalTriggerEvents.has(event.nativeEvent)) return;
      childProps.onContextMenuCapture?.(event);
      if (disabled || drawnElsewhere(event)) return;
      if (fromKeyboard.has(event.nativeEvent)) return;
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
    },
    onContextMenu: (event) => {
      if (internalTriggerEvents.has(event.nativeEvent)) return;
      childProps.onContextMenu?.(event);
      if (disabled || event.defaultPrevented || drawnElsewhere(event)) return;
      event.preventDefault();
      openAt(event.clientX, event.clientY);
    },
    onKeyDown: (event) => {
      childProps.onKeyDown?.(event);
      if (event.defaultPrevented || disabled || !isContextMenuKey(event))
        return;
      if (drawnElsewhere(event)) return;
      // Focus may sit on a control inside the record (a card's Open
      // button): the record's menu opens under that control. Text fields
      // keep the key; a nested record has already answered and stopped it.
      const focused =
        event.target instanceof HTMLElement
          ? event.target
          : event.currentTarget;
      if (focused !== event.currentTarget && isEditableTarget(focused)) return;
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
    },
  });

  return (
    <>
      {targetElement}
      {runtime &&
        typeof document !== "undefined" &&
        createPortal(
          <MountedContextMenu
            runtime={runtime}
            triggerRef={hiddenTrigger}
            placeMenu={placeMenu}
            label={label}
            indicators={indicators}
            menu={menu}
            openedByKey={openedByKey}
            onOpenChange={handleOpenChange}
            {...(onCloseAutoFocus && { onCloseAutoFocus })}
          />,
          document.body,
        )}
    </>
  );
}
