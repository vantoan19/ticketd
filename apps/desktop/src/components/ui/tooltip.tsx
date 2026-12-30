import * as React from "react";
import { cn } from "cn";
import { Tooltip as TooltipPrimitive } from "radix-ui";
import { Kbd } from "@/components/ui/kbd";
import { useVisited } from "@/hooks/use-visited";
import { tooltipAutoFocusIntent } from "./tooltip-focus-intent";

type Side = "top" | "right" | "bottom" | "left";

// DESIGN.md section 4, tooltip row: one provider for the app, so moving along a
// toolbar shows the next label at once instead of waiting again.
const DELAY_MS = 400;
const SKIP_DELAY_MS = 300;

const ProviderMounted = React.createContext(false);
const DefaultSide = React.createContext<Side | undefined>(undefined);
const TooltipPortalContainer = React.createContext<HTMLElement | null>(null);

function TooltipLayer({
  container,
  children,
}: {
  container: HTMLElement | null;
  children: React.ReactNode;
}) {
  return (
    <TooltipPortalContainer value={container}>
      {children}
    </TooltipPortalContainer>
  );
}

/**
 * The app-level tooltip provider: 400ms before the first label, then 300ms in
 * which the next one opens without waiting. Mount it once at the root. A
 * Tooltip rendered outside it (a test, a detached portal) brings its own.
 *
 * A label is not a place to travel to (it has pointer-events off, see
 * styles.css), so the content is not hoverable: Radix's grace area, which
 * waits for the pointer to reach a hoverable chip, would otherwise keep the
 * label open and hold the next control's label shut when that control lies
 * under the chip (the sidebar's side-right chips do).
 */
function TooltipProvider({
  delayDuration = DELAY_MS,
  skipDelayDuration = SKIP_DELAY_MS,
  disableHoverableContent = true,
  ...props
}: React.ComponentProps<typeof TooltipPrimitive.Provider>) {
  React.useEffect(trackNavigationKeys, []);
  return (
    <ProviderMounted value={true}>
      <TooltipPrimitive.Provider
        data-slot="tooltip-provider"
        delayDuration={delayDuration}
        skipDelayDuration={skipDelayDuration}
        disableHoverableContent={disableHoverableContent}
        {...props}
      />
    </ProviderMounted>
  );
}

/**
 * Sets the side tooltips open on inside a region: `right` for the sidebar and
 * the rail, `bottom` for pane headers and toolbars. Outside any region,
 * inline items open on `top`.
 */
function TooltipSide({
  side,
  children,
}: {
  side: Side;
  children: React.ReactNode;
}) {
  return <DefaultSide value={side}>{children}</DefaultSide>;
}

// Focus opens a tooltip only when the person moved it there with the keyboard.
// Focus that a closing menu or dialog returns to its opener (after Escape,
// Enter or a click) must not show the label over the screen it came back to.
const NAVIGATION_KEYS = new Set([
  "Tab",
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Home",
  "End",
]);
const NAVIGATION_WINDOW_MS = 100;
let lastNavigation = -Infinity;
let lastListNavigation = -Infinity;
let tracking = false;

function trackNavigationKeys() {
  if (tracking || typeof document === "undefined") return;
  tracking = true;
  document.addEventListener(
    "keydown",
    (event) => {
      const now = performance.now();
      lastNavigation = NAVIGATION_KEYS.has(event.key) ? now : -Infinity;
      lastListNavigation =
        (event.key === "j" || event.key === "k") &&
        !event.metaKey &&
        !event.ctrlKey &&
        !event.altKey
          ? now
          : -Infinity;
    },
    true,
  );
}

function focusFromNavigation(includeListShortcuts = false) {
  const time = includeListShortcuts
    ? Math.max(lastNavigation, lastListNavigation)
    : lastNavigation;
  return performance.now() - time < NAVIGATION_WINDOW_MS;
}

// A label must not open, or outlive the moment, a menu, select or dialog is
// layered over its trigger. A tooltip inside that overlay is unaffected, and a
// list always shown in a dialog or pane (a picker) is not an overlay.
const OVERLAY =
  '[role="dialog"], [role="alertdialog"], [role="menu"], [data-radix-popper-content-wrapper] [role="listbox"]';

function inDialog(node: Element) {
  return !!node.closest('[role="dialog"], [role="alertdialog"]');
}

// Shared DOM mutation tracker so 120Hz tooltip pointermove checks are O(1)
// when no DOM mutations occurred, instead of running querySelectorAll(OVERLAY)
// on every mouse movement.
let overlayObserver: MutationObserver | null = null;
let observedBody: HTMLElement | null = null;
let observerCtor: typeof MutationObserver | null = null;
let overlayCacheValid = false;
let cachedOverlays: Element[] = [];
let mountedTooltips = 0;
const openTooltipListeners = new Set<() => void>();

function disconnectOverlayObserver() {
  overlayObserver?.disconnect();
  overlayObserver = null;
  observedBody = null;
  observerCtor = null;
  overlayCacheValid = false;
  cachedOverlays = [];
}

// eslint-disable-next-line react-refresh/only-export-components
export function resetOverlayObserverForTests() {
  disconnectOverlayObserver();
  openTooltipListeners.clear();
  mountedTooltips = 0;
}

function ensureOverlayObserver(): MutationObserver | null {
  if (
    typeof document === "undefined" ||
    typeof MutationObserver === "undefined" ||
    !document.body
  ) {
    return null;
  }
  if (mountedTooltips === 0 && openTooltipListeners.size === 0) {
    return null;
  }
  if (
    overlayObserver &&
    observedBody === document.body &&
    observerCtor === globalThis.MutationObserver
  ) {
    return overlayObserver;
  }
  disconnectOverlayObserver();
  observedBody = document.body;
  observerCtor = globalThis.MutationObserver;
  overlayObserver = new MutationObserver(() => {
    overlayCacheValid = false;
    if (openTooltipListeners.size > 0) {
      for (const listener of openTooltipListeners) listener();
    }
  });
  overlayObserver.observe(document.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["role", "data-radix-popper-content-wrapper"],
  });
  return overlayObserver;
}

function currentOverlays(): readonly Element[] {
  if (typeof document === "undefined") return [];
  const observer = ensureOverlayObserver();
  if (!observer) {
    return Array.from(document.querySelectorAll(OVERLAY));
  }
  // Catch synchronous DOM mutations in the same tick before microtasks flush.
  if (overlayCacheValid && observer.takeRecords().length > 0) {
    overlayCacheValid = false;
    if (openTooltipListeners.size > 0) {
      queueMicrotask(() => {
        for (const listener of openTooltipListeners) listener();
      });
    }
  }
  if (!overlayCacheValid) {
    cachedOverlays = Array.from(document.querySelectorAll(OVERLAY));
    overlayCacheValid = true;
  }
  return cachedOverlays;
}

function coveredByOverlay(trigger: Element | null) {
  const overlays = currentOverlays();
  if (overlays.length === 0) return false;
  for (const overlay of overlays) {
    if (!trigger || !overlay.contains(trigger)) return true;
  }
  return false;
}

/**
 * A short label for the control it wraps (DESIGN.md section 4, P4). It opens
 * on hover after the provider's delay and on keyboard focus, never on focus
 * that returns after a menu or dialog closes, nor on focus inside a dialog.
 * With no `content` nothing is rendered but the child, so a hidden tooltip can
 * never catch Escape.
 *
 * - `content`: the label; for icon-only controls use IconButton, which also
 *   names the button. Never the only place an explanation lives.
 * - `shortcut`: keys shown as Kbd chips after the label ("New ticket  C").
 * - `side`: overrides the region's side (see TooltipSide).
 * - `overflowOnly`: for a truncated name whose full text is the content. The
 *   label shows only while the child's text is actually cut (P4), so a name
 *   that fits never repeats itself. The child clips its own text.
 *
 * The child must take a ref and DOM props (a button, link, or a `<time
 * tabIndex={0}>`); non-focusable children use hover and can share a nearby
 * control's keyboard focus through `focusTarget`.
 */
function Tooltip({
  content,
  shortcut,
  side,
  align = "center",
  children,
  disabled = false,
  overflowOnly = false,
  openOnPress = false,
  deferKeyboardFocus = false,
  focusTarget,
  allowPopoverFocus = false,
  fallbackSide = "top",
}: {
  content: React.ReactNode;
  shortcut?: string | string[];
  side?: Side;
  /** The side outside any TooltipSide region: top for inline items. */
  fallbackSide?: Side;
  /** Lets a compact list row reveal overflow on keyboard focus within its popover. */
  allowPopoverFocus?: boolean;
  align?: "start" | "center" | "end";
  children: React.ReactElement;
  /** Keeps the label closed (for example while the control is being dragged). */
  disabled?: boolean;
  overflowOnly?: boolean;
  /** Keeps an icon disclosure available to touch and pointer users on press. */
  openOnPress?: boolean;
  /** Wait for focus to settle when cards are quickly traversed with the keyboard. */
  deferKeyboardFocus?: boolean;
  /** Uses an existing focusable control while keeping the child as the hover anchor. */
  focusTarget?: (anchor: HTMLElement) => HTMLElement | null;
}) {
  const regionSide = React.useContext(DefaultSide);
  const hasProvider = React.useContext(ProviderMounted);
  const [open, setOpen] = React.useState(false);
  const [cut, setCut] = React.useState(false);
  // A list holds hundreds of labels nobody opens: one is built the first time it opens.
  const opened = useVisited(open);
  const measure = React.useCallback(
    (node: HTMLElement) => {
      if (overflowOnly)
        setCut(
          node.scrollWidth > node.clientWidth ||
            node.scrollHeight > node.clientHeight,
        );
    },
    [overflowOnly],
  );
  const empty =
    content === null ||
    content === undefined ||
    content === false ||
    content === "";
  const trigger = React.useRef<HTMLElement | null>(null);
  const deferredFocus = React.useRef<number | undefined>(undefined);
  const cancelDeferredFocus = React.useCallback(() => {
    window.clearTimeout(deferredFocus.current);
    deferredFocus.current = undefined;
  }, []);
  React.useEffect(
    () => cancelDeferredFocus,
    [cancelDeferredFocus, deferKeyboardFocus, disabled],
  );
  const setTrigger = React.useCallback((node: HTMLElement | null) => {
    if (!node) setOpen(false);
    trigger.current = node;
  }, []);
  React.useEffect(() => {
    const anchor = trigger.current;
    if (!anchor || !focusTarget || disabled || empty) return;
    const target = focusTarget(anchor);
    if (!target) return;
    const openFromFocus = () => {
      const popover = allowPopoverFocus
        ? target.closest<HTMLElement>('[data-slot="popover-content"]')
        : null;
      const fromAutoFocus = tooltipAutoFocusIntent(popover);
      if (
        (fromAutoFocus ?? focusFromNavigation(true)) &&
        (!inDialog(target) || popover) &&
        !coveredByOverlay(target)
      ) {
        measure(anchor);
        setOpen(true);
      }
    };
    const close = () => setOpen(false);
    target.addEventListener("focus", openFromFocus);
    target.addEventListener("blur", close);
    target.addEventListener("click", close);
    return () => {
      target.removeEventListener("focus", openFromFocus);
      target.removeEventListener("blur", close);
      target.removeEventListener("click", close);
    };
  }, [allowPopoverFocus, disabled, empty, focusTarget, measure]);
  React.useEffect(() => {
    if (empty) return;
    mountedTooltips += 1;
    return () => {
      mountedTooltips = Math.max(0, mountedTooltips - 1);
      if (mountedTooltips === 0 && openTooltipListeners.size === 0) {
        disconnectOverlayObserver();
      }
    };
  }, [empty]);
  React.useEffect(() => {
    if (!open) return;
    ensureOverlayObserver();
    const check = () => {
      if (!trigger.current?.isConnected || coveredByOverlay(trigger.current)) {
        setOpen(false);
      }
    };
    openTooltipListeners.add(check);
    return () => {
      openTooltipListeners.delete(check);
      if (mountedTooltips === 0 && openTooltipListeners.size === 0) {
        disconnectOverlayObserver();
      }
    };
  }, [open]);

  if (empty) return children;

  const keys =
    shortcut === undefined
      ? []
      : Array.isArray(shortcut)
        ? shortcut
        : [shortcut];
  const root = (
    <TooltipPrimitive.Root
      data-slot="tooltip"
      open={open && !disabled && (!overflowOnly || cut)}
      onOpenChange={(next) => {
        if (deferKeyboardFocus) cancelDeferredFocus();
        if (next && (disabled || coveredByOverlay(trigger.current))) return;
        setOpen(next);
      }}
    >
      <TooltipPrimitive.Trigger
        asChild
        // Radix composes this with the child's own ref.
        ref={setTrigger}
        onPointerEnter={(event) => measure(event.currentTarget)}
        onClick={
          openOnPress
            ? (event) => {
                event.preventDefault();
                if (!disabled && !coveredByOverlay(trigger.current))
                  setOpen(true);
              }
            : undefined
        }
        // A label that cannot open must not tell the provider it did: the
        // provider would wait for a close that never comes, and open the next
        // control's label at once, with no delay and no fade. Radix skips its
        // own open when the event is default-prevented.
        onPointerMove={(event) => {
          if (disabled || coveredByOverlay(trigger.current))
            event.preventDefault();
        }}
        onFocus={(event) => {
          measure(event.currentTarget);
          // Radix skips its own open when the event is default-prevented.
          // Inside a dialog the label never opens on focus: it would be the top
          // layer and take the Escape that should close the dialog (after Tab
          // to Close). The control keeps its accessible name.
          if (!focusFromNavigation() || inDialog(event.currentTarget)) {
            event.preventDefault();
          } else if (deferKeyboardFocus) {
            event.preventDefault();
            if (disabled) return;
            const target = event.currentTarget;
            cancelDeferredFocus();
            deferredFocus.current = window.setTimeout(() => {
              deferredFocus.current = undefined;
              if (
                document.activeElement === target &&
                !coveredByOverlay(target)
              )
                setOpen(true);
            }, DELAY_MS);
          }
        }}
        {...(deferKeyboardFocus && {
          onBlur: cancelDeferredFocus,
          onKeyDown: (event: React.KeyboardEvent) => {
            if (!NAVIGATION_KEYS.has(event.key)) cancelDeferredFocus();
          },
        })}
      >
        {children}
      </TooltipPrimitive.Trigger>
      {opened && (
        <TooltipContent side={side ?? regionSide ?? fallbackSide} align={align}>
          {content}
          {keys.map((key) => (
            <Kbd key={key} tone="inverted">
              {key}
            </Kbd>
          ))}
        </TooltipContent>
      )}
    </TooltipPrimitive.Root>
  );
  return hasProvider ? root : <TooltipProvider>{root}</TooltipProvider>;
}

/**
 * The chip itself: `--tooltip` on `--tooltip-foreground`, 12/16 text, 4px 8px
 * padding, at most 240px wide and wrapping, no arrow. Internal: Tooltip places
 * it.
 */
function TooltipContent({
  className,
  sideOffset = 6,
  collisionPadding = 8,
  children,
  ...props
}: React.ComponentProps<typeof TooltipPrimitive.Content>) {
  const container = React.useContext(TooltipPortalContainer);
  return (
    <TooltipPrimitive.Portal container={container}>
      <TooltipPrimitive.Content
        data-slot="tooltip-content"
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        className={cn(
          "ui-tooltip z-50 flex w-fit flex-wrap items-center gap-2 origin-(--radix-tooltip-content-transform-origin)",
          className,
        )}
        {...props}
      >
        {children}
      </TooltipPrimitive.Content>
    </TooltipPrimitive.Portal>
  );
}

export { Tooltip, TooltipLayer, TooltipProvider, TooltipSide };
