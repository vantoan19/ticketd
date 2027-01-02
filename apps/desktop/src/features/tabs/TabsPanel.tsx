import { DesktopIcon } from "@/components/ui/desktop-icon";
import { cn } from "cn";

import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { ReturnCrumb } from "@/components/ui/list-header";
import { useMenuParts } from "@/components/ui/menu-parts";
import { Tooltip } from "@/components/ui/tooltip";
import {
  MIN_TABS_PANEL_WIDTH,
  clampTabsPanelWidth,
  maxTabsPanelWidth,
  writeTabsPanelWidth,
} from "@/features/tabs/tabs-storage";
import { shortcutLabel } from "@/lib/shortcuts";
import "./main-object-layout.css";
import "./tabs-panel.css";

export type TabsPanelItem = {
  key: string;
  title: string;
  preview: boolean;
  icon?: ReactNode;
  /** Announce a named icon (such as a ticket status) as part of the tab description. */
  describeIcon?: boolean;
  tooltip?: string;
  /** Something in this tab waits for the person, even while another tab is open. */
  mark?: "asks" | "unsaved" | undefined;
  /** The row's name in the All tabs list, when the tab's short title does not say enough. */
  listName?: ReactNode;
  /** What is happening in the tab, shown at the end of its row in the All tabs list. */
  listState?: string | undefined;
  /** Show tooltip on hover even when the label is not truncated (e.g. Terminal folder/status). */
  tooltipAlways?: boolean | undefined;
  /** Context menu rows shown before Close actions (e.g. `Hide from agents`). */
  leadingContextMenu?: (() => ReactNode) | undefined;
  /** Context menu rows shown after Close actions (e.g. file path actions). */
  extraContextMenu?: (() => ReactNode) | undefined;
};

const PREVIEW_HELP =
  "The next item replaces this preview. Double-click or press Enter to keep it.";

const DOUBLE_TAP_MS = 360;
const KEYBOARD_STEP = 10;
const KEYBOARD_FAST_STEP = 40;

function tabLengthClass(title: string): string | undefined {
  if (title.length >= 13) return "tabs-tab-long";
  if (title.length >= 10) return "tabs-tab-mid";
  return undefined;
}

function TabContextMenu({
  preview,
  hasOthers,
  hasRight,
  onKeep,
  onClose,
  onCloseOthers,
  onCloseToRight,
  leading,
  extra,
}: {
  preview: boolean;
  hasOthers: boolean;
  hasRight: boolean;
  onKeep?: (() => void) | undefined;
  onClose: () => void;
  onCloseOthers?: (() => void) | undefined;
  onCloseToRight?: (() => void) | undefined;
  leading?: (() => ReactNode) | undefined;
  extra?: (() => ReactNode) | undefined;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      {leading && (
        <>
          {leading()}
          <Separator />
        </>
      )}
      {preview && onKeep && (
        <>
          <Item onSelect={onKeep}>
            <DesktopIcon name="Pin" />
            Keep tab
          </Item>
          <Separator />
        </>
      )}
      <Item onSelect={onClose}>
        <DesktopIcon name="X" />
        Close tab
      </Item>
      {onCloseOthers && hasOthers && (
        <Item onSelect={onCloseOthers}>
          <DesktopIcon name="ListX" />
          Close other tabs
        </Item>
      )}
      {onCloseToRight && hasRight && (
        <Item onSelect={onCloseToRight}>
          <DesktopIcon name="ArrowRightToLine" />
          Close tabs to the right
        </Item>
      )}
      {extra && (
        <>
          <Separator />
          {extra()}
        </>
      )}
    </>
  );
}

const MARK_DESCRIPTION = {
  asks: "Waits for your answer",
  unsaved: "Not saved",
};

/**
 * Shared right-hand Tabs panel shell (`520px` default, `[410, canvas - 480]` clamped).
 * Designed for reuse across Chat, Ticket, and Plan main objects.
 */
export function TabsPanel({
  open,
  hidden = false,
  tabs,
  activeKey,
  width,
  canvasWidth,
  minMainWidth,
  expanded,
  returnTo,
  keepExpand = false,
  onToggleExpand,
  onSelectTab,
  onKeepTab,
  onCloseTab,
  onCloseOtherTabs,
  onCloseTabsToRight,
  onResizeWidth,
  onResizeCommit,
  newTabControl,
  emptyState,
  panelRef,
  presentation,
  onKeyDown,
  children,
}: {
  open: boolean;
  hidden?: boolean | undefined;
  tabs: readonly TabsPanelItem[];
  activeKey: string | null;
  width: number;
  canvasWidth: number;
  minMainWidth?: number | undefined;
  expanded: boolean;
  returnTo?: string | undefined;
  /** A ticket or Plan keeps the expand control beside its way back. */
  keepExpand?: boolean;
  onToggleExpand: () => void;
  onSelectTab: (key: string) => void;
  onKeepTab?: (key: string) => void;
  onCloseTab: (key: string) => void;
  onCloseOtherTabs?: (key: string) => void;
  onCloseTabsToRight?: (key: string) => void;
  onResizeWidth: (width: number) => void;
  onResizeCommit?: (width: number) => void;
  /** Optional custom `+` control (e.g., Terminal/Browser menu in later slices). */
  newTabControl?: ReactNode;
  emptyState?: ReactNode;
  panelRef?: React.Ref<HTMLElement>;
  presentation?: "chat";
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
  children?: ReactNode;
}) {
  const baseId = useId();
  const returnRef = useRef<HTMLDivElement>(null);
  const stripRef = useRef<HTMLDivElement>(null);
  const lastTapRef = useRef<{ key: string; at: number } | null>(null);
  const lastKeptRef = useRef<{ key: string; at: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const [overflow, setOverflow] = useState({ start: false, end: false });

  useLayoutEffect(() => {
    if (!open || !returnTo) return;
    const focused = document.activeElement;
    if (focused === document.body || focused?.closest("[inert]")) {
      returnRef.current
        ?.querySelector("button")
        ?.focus({ preventScroll: true });
    }
  }, [open, returnTo]);

  useEffect(() => {
    document.documentElement.classList.toggle("tabs-resizing", dragging);
    return () => {
      document.documentElement.classList.remove("tabs-resizing");
    };
  }, [dragging]);

  const clamped = clampTabsPanelWidth(width, canvasWidth, minMainWidth);
  const maxWidth = maxTabsPanelWidth(canvasWidth, minMainWidth);
  const maxAria = Number.isFinite(maxWidth)
    ? maxWidth
    : Math.max(clamped, MIN_TABS_PANEL_WIDTH);

  const updateOverflow = useCallback(() => {
    const strip = stripRef.current;
    if (!strip) {
      setOverflow({ start: false, end: false });
      return;
    }
    const maxScroll = strip.scrollWidth - strip.clientWidth;
    const start = strip.scrollLeft > 1;
    const end = maxScroll > 1 && strip.scrollLeft < maxScroll - 1;
    setOverflow((previous) =>
      previous.start === start && previous.end === end
        ? previous
        : { start, end },
    );
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    updateOverflow();
  }, [open, tabs, clamped, expanded, updateOverflow]);

  const revealActiveTab = useCallback(() => {
    if (!activeKey) return;
    const strip = stripRef.current;
    const tab = Array.from(
      strip?.querySelectorAll<HTMLElement>("[data-tab-key]") ?? [],
    ).find((element) => element.dataset.tabKey === activeKey);
    tab?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
  }, [activeKey]);

  useLayoutEffect(() => {
    if (open) revealActiveTab();
  }, [open, revealActiveTab, tabs.length]);

  useEffect(() => {
    if (!open) return;
    const strip = stripRef.current;
    if (!strip || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      revealActiveTab();
      updateOverflow();
    });
    observer.observe(strip);
    return () => observer.disconnect();
  }, [open, revealActiveTab, updateOverflow]);

  const commitWidth = useCallback(
    (nextWidth: number) => {
      const next = clampTabsPanelWidth(nextWidth, canvasWidth, minMainWidth);
      onResizeWidth(next);
      writeTabsPanelWidth(next);
      onResizeCommit?.(next);
    },
    [canvasWidth, minMainWidth, onResizeWidth, onResizeCommit],
  );

  const handleResizerPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (expanded || event.button !== 0) return;
    event.preventDefault();
    const target = event.currentTarget;
    const pointerId = event.pointerId;
    if (typeof target.setPointerCapture === "function") {
      try {
        target.setPointerCapture(pointerId);
      } catch {
        // Synthetic pointer events in tests may not have an active pointer id.
      }
    }
    const startX = event.clientX;
    const startWidth = clamped;
    let latest = startWidth;
    let finished = false;
    setDragging(true);

    const onMove = (moveEvent: globalThis.PointerEvent) => {
      latest = clampTabsPanelWidth(
        startWidth + (startX - moveEvent.clientX),
        canvasWidth,
        minMainWidth,
      );
      onResizeWidth(latest);
    };

    const finish = () => {
      if (finished) return;
      finished = true;
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", finish);
      window.removeEventListener("pointercancel", finish);
      target.removeEventListener("lostpointercapture", finish);
      if (
        typeof target.hasPointerCapture === "function" &&
        typeof target.releasePointerCapture === "function"
      ) {
        try {
          if (target.hasPointerCapture(pointerId)) {
            target.releasePointerCapture(pointerId);
          }
        } catch {
          // Ignore if capture was already released.
        }
      }
      setDragging(false);
      commitWidth(latest);
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", finish);
    window.addEventListener("pointercancel", finish);
    target.addEventListener("lostpointercapture", finish);
  };

  const handleResizerKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (expanded) return;
    const step = event.shiftKey ? KEYBOARD_FAST_STEP : KEYBOARD_STEP;
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      commitWidth(clamped + step);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      commitWidth(clamped - step);
    } else if (event.key === "Home") {
      event.preventDefault();
      commitWidth(MIN_TABS_PANEL_WIDTH);
    } else if (event.key === "End") {
      event.preventDefault();
      commitWidth(maxAria);
    }
  };

  const promotePreview = useCallback(
    (key: string) => {
      lastKeptRef.current = { key, at: performance.now() };
      onKeepTab?.(key);
    },
    [onKeepTab],
  );

  const activeTab = tabs.find((tab) => tab.key === activeKey) ?? tabs[0];

  const handleStripKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target instanceof HTMLButtonElement) {
      const strip = stripRef.current;
      const triggers = Array.from(
        strip?.querySelectorAll<HTMLButtonElement>('[role="tab"]') ?? [],
      );
      const currentIndex = triggers.indexOf(event.target);
      if (currentIndex >= 0 && triggers.length > 0) {
        if (event.key === "Delete") {
          const currentTab = tabs[currentIndex];
          if (currentTab) {
            event.preventDefault();
            onCloseTab(currentTab.key);
          }
          return;
        }
        let nextIndex = -1;
        if (event.key === "ArrowRight") {
          nextIndex = (currentIndex + 1) % triggers.length;
        } else if (event.key === "ArrowLeft") {
          nextIndex = (currentIndex - 1 + triggers.length) % triggers.length;
        } else if (event.key === "Home") {
          nextIndex = 0;
        } else if (event.key === "End") {
          nextIndex = triggers.length - 1;
        }
        if (nextIndex >= 0) {
          event.preventDefault();
          const nextTab = tabs[nextIndex];
          if (nextTab && nextTab.key !== activeTab?.key) {
            onSelectTab(nextTab.key);
          }
          triggers[nextIndex]?.focus({ preventScroll: true });
        }
      }
    }
  };

  if (!open) return null;

  const activeTabId = activeTab ? `${baseId}-tab-${activeTab.key}` : undefined;
  const panelBodyId = `${baseId}-panel`;
  const resolvedEmptyState = emptyState ?? (
    <div className="tabs-empty-copy">
      <p className="tabs-empty-title">No tabs yet</p>
      <p className="tabs-empty-hint">
        <Kbd>{shortcutLabel("tabs-open-terminal")}</Kbd>
        <span>opens a Terminal</span>
      </p>
    </div>
  );

  return (
    <aside
      ref={panelRef}
      className="tabs-panel"
      aria-label="Tabs"
      hidden={hidden}
      inert={hidden || undefined}
      data-tabs-panel=""
      data-presentation={presentation}
      data-expanded={expanded ? "" : undefined}
      onKeyDown={onKeyDown}
      style={
        !expanded
          ? ({ "--tabs-panel-width": `${clamped}px` } as CSSProperties)
          : undefined
      }
    >
      <span id={`${baseId}-preview`} hidden>
        {presentation === "chat" ? PREVIEW_HELP : "Preview tab"}
      </span>
      {!expanded && (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize Tabs"
          aria-valuemin={MIN_TABS_PANEL_WIDTH}
          aria-valuemax={maxAria}
          aria-valuenow={clamped}
          aria-valuetext={`${clamped} pixels`}
          tabIndex={0}
          className="tabs-resizer"
          data-dragging={dragging ? "true" : undefined}
          onPointerDown={handleResizerPointerDown}
          onKeyDown={handleResizerKeyDown}
        />
      )}
      <div className="tph">
        {returnTo && (
          <div ref={returnRef} className="tph-return">
            <ReturnCrumb
              origin={returnTo}
              arrowSize={keepExpand ? 16 : 14}
              onReturn={onToggleExpand}
              separator={false}
            />
          </div>
        )}
        <div
          ref={stripRef}
          role="tablist"
          aria-label="Tabs"
          className={cn(
            "tabs-strip",
            overflow.start && "overflow-start",
            overflow.end && "overflow-end",
          )}
          onScroll={updateOverflow}
          onKeyDown={handleStripKeyDown}
        >
          {tabs.map((tab, index) => {
            const isActive = activeTab?.key === tab.key;
            const lengthClass = tabLengthClass(tab.title);
            const hasOthers = tabs.length > 1;
            const hasRight = index < tabs.length - 1;
            const previewHelp = tab.preview && presentation === "chat";
            const iconDescriptionId = tab.describeIcon
              ? `${baseId}-icon-${tab.key}`
              : undefined;
            const descriptionIds = [
              iconDescriptionId,
              tab.preview ? `${baseId}-preview` : undefined,
            ]
              .filter(Boolean)
              .join(" ");
            const fullTitle = tab.tooltip ?? tab.title;
            // Keeping a Chat preview changes the tooltip but keeps the focused trigger.
            const tooltip = previewHelp ? (
              <>
                <div>{fullTitle}</div>
                <div>{PREVIEW_HELP}</div>
              </>
            ) : presentation === "chat" ? (
              fullTitle
            ) : (
              tab.tooltip
            );
            const tabTrigger = (
              <button
                type="button"
                role="tab"
                id={`${baseId}-tab-${tab.key}`}
                tabIndex={isActive ? 0 : -1}
                aria-selected={isActive}
                aria-controls={panelBodyId}
                aria-label={tab.describeIcon ? tab.title : undefined}
                aria-describedby={descriptionIds || undefined}
                aria-description={tab.mark && MARK_DESCRIPTION[tab.mark]}
                className="tabs-tab-trigger"
                onClick={(event) => {
                  const now = performance.now();
                  const prev = lastTapRef.current;
                  const fastDoubleTap =
                    prev !== null &&
                    prev.key === tab.key &&
                    now - prev.at < DOUBLE_TAP_MS;
                  if (
                    tab.preview &&
                    onKeepTab &&
                    (event.detail >= 2 || fastDoubleTap)
                  ) {
                    lastTapRef.current = null;
                    promotePreview(tab.key);
                  } else {
                    lastTapRef.current = { key: tab.key, at: now };
                  }
                  if (tab.key !== activeTab?.key) {
                    onSelectTab(tab.key);
                  }
                }}
                onDoubleClick={() => {
                  if (!tab.preview || !onKeepTab) return;
                  const lastKept = lastKeptRef.current;
                  if (
                    lastKept &&
                    lastKept.key === tab.key &&
                    performance.now() - lastKept.at < 80
                  ) {
                    return;
                  }
                  promotePreview(tab.key);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && tab.preview && onKeepTab) {
                    event.preventDefault();
                    promotePreview(tab.key);
                  }
                }}
              >
                {tab.icon && (
                  <span id={iconDescriptionId} className="tabs-tab-icon">
                    {tab.icon}
                  </span>
                )}
                <span className="tabs-tab-label">{tab.title}</span>
              </button>
            );

            return (
              <ContextMenuTarget
                key={tab.key}
                ring="row"
                selected={isActive}
                label={`${tab.title} actions`}
                menu={() => (
                  <TabContextMenu
                    preview={tab.preview}
                    hasOthers={hasOthers}
                    hasRight={hasRight}
                    onKeep={onKeepTab ? () => onKeepTab(tab.key) : undefined}
                    onClose={() => onCloseTab(tab.key)}
                    onCloseOthers={
                      onCloseOtherTabs
                        ? () => onCloseOtherTabs(tab.key)
                        : undefined
                    }
                    onCloseToRight={
                      onCloseTabsToRight
                        ? () => onCloseTabsToRight(tab.key)
                        : undefined
                    }
                    leading={tab.leadingContextMenu}
                    extra={tab.extraContextMenu}
                  />
                )}
              >
                <div
                  className={cn(
                    "tabs-tab",
                    isActive && "on",
                    tab.preview && "preview",
                    lengthClass,
                  )}
                  data-tab-key={tab.key}
                  data-preview={tab.preview ? "" : undefined}
                  data-mark={tab.mark}
                  onClick={(event) => {
                    if (event.target !== event.currentTarget) return;
                    if (tab.key !== activeTab?.key) {
                      onSelectTab(tab.key);
                    }
                  }}
                >
                  {tooltip ? (
                    <Tooltip
                      content={tooltip}
                      overflowOnly={!previewHelp && !tab.tooltipAlways}
                    >
                      {tabTrigger}
                    </Tooltip>
                  ) : (
                    tabTrigger
                  )}
                  <Tooltip content="Close tab">
                    <button
                      type="button"
                      className="tabs-tab-close"
                      tabIndex={isActive ? 0 : -1}
                      aria-label={`Close ${tab.title}`}
                      onClick={(event) => {
                        event.stopPropagation();
                        onCloseTab(tab.key);
                      }}
                    >
                      <DesktopIcon name="X" size={14} />
                    </button>
                  </Tooltip>
                </div>
              </ContextMenuTarget>
            );
          })}
        </div>
        <div className="tph-actions">
          {(overflow.start || overflow.end) && (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  data-tabs-count=""
                  aria-label={`All ${tabs.length} tabs`}
                >
                  {tabs.length}
                  <DesktopIcon name="ChevronDown" size={14} />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" data-tabs-list="">
                <DropdownMenuRadioGroup
                  aria-label="All tabs"
                  value={activeTab?.key ?? ""}
                  onValueChange={onSelectTab}
                >
                  {tabs.map((tab) => (
                    <DropdownMenuRadioItem key={tab.key} value={tab.key}>
                      <span className="tabs-list-icon">{tab.icon}</span>
                      <span className="tabs-list-name">
                        {tab.listName ?? tab.title}
                      </span>
                      {(tab.listState ?? tab.mark) && (
                        <span className="tabs-list-state">
                          {tab.mark === "unsaved" && (
                            <span className="tabs-mark" aria-hidden="true" />
                          )}
                          {tab.listState ??
                            (tab.mark === "unsaved"
                              ? "Not saved"
                              : "Waits for you")}
                        </span>
                      )}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
          {newTabControl ?? (
            <Tooltip content="New tab" fallbackSide="bottom">
              <span className="inline-flex">
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  aria-label="New tab"
                  disabled
                >
                  <DesktopIcon name="Plus" />
                </Button>
              </span>
            </Tooltip>
          )}
          {(!returnTo || keepExpand) && (
            <IconButton
              size="icon-compact"
              label={expanded && !returnTo ? "Restore layout" : "Expand Tabs"}
              aria-pressed={expanded && !returnTo}
              onClick={onToggleExpand}
            >
              {expanded && !returnTo ? (
                <DesktopIcon name="Minimize2" />
              ) : (
                <DesktopIcon name="Maximize2" />
              )}
            </IconButton>
          )}
        </div>
      </div>
      {tabs.length === 0 ? (
        <div className="tabs-empty">{resolvedEmptyState}</div>
      ) : (
        <div
          role="tabpanel"
          id={panelBodyId}
          aria-labelledby={activeTabId}
          className="tabs-body"
        >
          {children}
        </div>
      )}
    </aside>
  );
}
