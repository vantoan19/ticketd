import { ChevronDown, List, PanelRight, X } from "lucide-react";
import {
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import { shortcutLabel } from "@/lib/shortcuts";
import {
  readDetailsSectionOpen,
  useMainObjectOwnerKey,
  writeDetailsSectionOpen,
} from "./record-tab-navigation";
import "./tabs-panel.css";
import "./main-object-details.css";

const MENU_OR_DIALOG_SELECTOR =
  '[role="menu"], [data-radix-popper-content-wrapper], [data-slot="context-menu-content"], [data-slot="dropdown-menu-content"], [role="alertdialog"]';

const INTERACTIVE_TARGET_SELECTOR =
  'button, a[href], input, textarea, select, [role="button"], [role="tab"], [role="menuitem"], [role="radio"], [role="checkbox"], [contenteditable]:not([contenteditable="false"]), [tabindex]:not([tabindex="-1"])';

/**
 * Docked `role="dialog" aria-label="Details"` popover rendered when remaining
 * main width is `< 480px`. Dismisses on Escape or outside pointer press.
 */
export function MainObjectDetailsPopover({
  id,
  open,
  onClose,
  returnFocus,
  children,
}: {
  id: string;
  open: boolean;
  onClose: () => void;
  returnFocus: RefObject<HTMLButtonElement | null>;
  children: ReactNode;
}) {
  const popoverRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const root = popoverRef.current;
    if (root) {
      const firstSection = root.querySelector<HTMLElement>(
        ".main-details-section-toggle",
      );
      const fallback = root.querySelector<HTMLElement>(
        'button:not(:disabled), [tabindex="0"]',
      );
      (firstSection ?? fallback)?.focus({ preventScroll: true });
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        document.querySelector(MENU_OR_DIALOG_SELECTOR)
      ) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      onClose();
      returnFocus.current?.focus({ preventScroll: true });
    };
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (popoverRef.current?.contains(target)) return;
      if (returnFocus.current?.contains(target)) return;
      if (
        target instanceof Element &&
        target.closest(MENU_OR_DIALOG_SELECTOR)
      ) {
        return;
      }
      const clickedInteractive =
        target instanceof Element &&
        Boolean(target.closest(INTERACTIVE_TARGET_SELECTOR));
      onClose();
      if (!clickedInteractive) {
        returnFocus.current?.focus({ preventScroll: true });
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open, onClose, returnFocus]);

  if (!open) return null;
  return (
    <div
      id={id}
      ref={popoverRef}
      role="dialog"
      aria-label="Details"
      data-details-popover=""
      className="main-details-popover"
    >
      <div className="pop-heading">
        <span>Details</span>
        <IconButton
          size="icon-compact"
          label="Close Details"
          onClick={() => {
            onClose();
            returnFocus.current?.focus({ preventScroll: true });
          }}
        >
          <X aria-hidden="true" />
        </IconButton>
      </div>
      {children}
    </div>
  );
}

/**
 * Collapsible section inside Ticket Details (`Properties`, `Linked`,
 * `Chats`) and Plan Details (`Progress`, `Spec`, `Recent changes`).
 */
export function MainObjectDetailsSection({
  title,
  count,
  defaultOpen = true,
  ownerKey: ownerKeyProp,
  actions,
  children,
}: {
  title: string;
  count?: number | undefined;
  defaultOpen?: boolean | undefined;
  ownerKey?: string | null | undefined;
  actions?: ReactNode | undefined;
  children: ReactNode;
}) {
  const contextOwnerKey = useMainObjectOwnerKey();
  const ownerKey = ownerKeyProp ?? contextOwnerKey;
  const [state, setState] = useState<{
    ownerKey: string | null;
    open: boolean;
  }>(() => ({
    ownerKey,
    open: readDetailsSectionOpen(ownerKey, title) ?? defaultOpen,
  }));
  if (state.ownerKey !== ownerKey) {
    setState({
      ownerKey,
      open: readDetailsSectionOpen(ownerKey, title) ?? defaultOpen,
    });
  }
  const open = state.open;
  const toggle = () => {
    setState((current) => {
      const next = !current.open;
      writeDetailsSectionOpen(ownerKey, title, next);
      return { ownerKey, open: next };
    });
  };
  return (
    <section
      className="main-details-section"
      aria-label={title}
      data-collapsed={!open ? "" : undefined}
    >
      <div className="main-details-section-head">
        <button
          type="button"
          className="main-details-section-toggle"
          aria-expanded={open}
          onClick={toggle}
        >
          <span className="main-details-section-title">{title}</span>
          <ChevronDown
            size={14}
            className="main-details-section-chevron"
            aria-hidden="true"
          />
          {count !== undefined && count > 0 && (
            <span className="main-details-section-count">{count}</span>
          )}
        </button>
        {actions && (
          <div className="main-details-section-actions">{actions}</div>
        )}
      </div>
      {open && <div className="main-details-section-body">{children}</div>}
    </section>
  );
}

/**
 * Shared header tail (`Details` + `Tabs`) placed immediately after `⋯` in
 * Ticket and Plan headers, matching Design v4 and Chat's header controls.
 */
export function MainObjectHeaderControls({
  detailsLabel,
  detailsOpen,
  detailsDocked = false,
  detailsId,
  detailsToggleRef,
  detailsAttention = false,
  onToggleDetails,
  tabsOpen,
  tabsRunningTerminal = false,
  onToggleTabs,
}: {
  detailsLabel: string;
  detailsOpen: boolean;
  detailsDocked?: boolean | undefined;
  detailsId?: string | undefined;
  detailsToggleRef?: RefObject<HTMLButtonElement | null> | undefined;
  detailsAttention?: boolean | undefined;
  onToggleDetails: () => void;
  tabsOpen: boolean;
  tabsRunningTerminal?: boolean | undefined;
  onToggleTabs: () => void;
}) {
  return (
    <>
      <IconButton
        ref={detailsToggleRef}
        type="button"
        data-details-toggle=""
        variant="ghost"
        size="icon-compact"
        label="Details"
        tooltipLabel={
          detailsOpen ? `Hide ${detailsLabel}` : `Show ${detailsLabel}`
        }
        aria-pressed={detailsOpen}
        aria-expanded={detailsOpen}
        aria-haspopup={detailsDocked ? "dialog" : undefined}
        aria-controls={detailsOpen ? detailsId : undefined}
        onClick={onToggleDetails}
      >
        <List aria-hidden="true" />
        {detailsAttention && <StatusDot tone="attention" size={6} />}
      </IconButton>
      <IconButton
        type="button"
        data-tabs-toggle=""
        variant="ghost"
        size="icon-compact"
        label="Tabs"
        tooltipLabel={tabsOpen ? "Hide Tabs" : "Show Tabs"}
        shortcut={shortcutLabel("tabs-open-terminal")}
        aria-pressed={tabsOpen}
        aria-expanded={tabsOpen}
        onClick={onToggleTabs}
      >
        <PanelRight aria-hidden="true" />
        {tabsRunningTerminal && (
          <span className="tabs-alive-dot" aria-hidden="true" />
        )}
      </IconButton>
    </>
  );
}
