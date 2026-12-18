import { ChevronDown, ChevronRight } from "lucide-react";
import {
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import {
  readDetailsSectionOpen,
  useMainObjectOwnerKey,
  writeDetailsSectionOpen,
} from "./record-tab-navigation";

const MENU_OR_DIALOG_SELECTOR =
  '[role="menu"], [data-radix-popper-content-wrapper], [data-slot="context-menu-content"], [data-slot="dropdown-menu-content"], [role="alertdialog"]';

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
      onClose();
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
      {children}
    </div>
  );
}

/**
 * Collapsible section inside Ticket Details (`Properties`, `Relationships`,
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
          {open ? (
            <ChevronDown size={13} aria-hidden="true" />
          ) : (
            <ChevronRight size={13} aria-hidden="true" />
          )}
          <span className="main-details-section-title">{title}</span>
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
      <Tooltip
        content={detailsOpen ? `Hide ${detailsLabel}` : `Show ${detailsLabel}`}
      >
        <Button
          ref={detailsToggleRef}
          type="button"
          data-details-toggle=""
          variant={detailsOpen ? "secondary" : "ghost"}
          size="compact"
          aria-label="Details"
          aria-pressed={detailsOpen}
          aria-expanded={detailsOpen}
          aria-controls={detailsOpen ? detailsId : undefined}
          onClick={onToggleDetails}
        >
          {detailsAttention && <StatusDot tone="attention" size={6} />}
          <span>Details</span>
        </Button>
      </Tooltip>
      <Tooltip content={tabsOpen ? "Hide Tabs" : "Show Tabs"}>
        <Button
          type="button"
          data-tabs-toggle=""
          variant={tabsOpen ? "secondary" : "ghost"}
          size="compact"
          aria-pressed={tabsOpen}
          aria-expanded={tabsOpen}
          onClick={onToggleTabs}
        >
          {tabsRunningTerminal && (
            <span className="tabs-alive-dot" aria-hidden="true" />
          )}
          <span>Tabs</span>
        </Button>
      </Tooltip>
    </>
  );
}
