import { FileText, Globe, Layers, Terminal, Ticket } from "lucide-react";
import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { Tooltip, TooltipLayer } from "@/components/ui/tooltip";
import type { HtmlStageCommands } from "@/features/attachments/HtmlStage";
import { openHtmlFindShortcut } from "@/features/attachments/html-preview-keys";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import {
  exportFile,
  openBlocked,
  storedBlocked,
} from "@/features/attachments/preview-actions";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { useTicket } from "@/features/tickets/open-ticket/use-ticket";
import { attachments } from "@/lib/api/attachments";
import { homeRelative, withoutVerbatim } from "@/lib/paths";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import "@/features/attachments/attachment-preview.css";
import { DocumentTabStage } from "./DocumentTabStage";
import { TabsPanel, type TabsPanelItem } from "./TabsPanel";
import {
  useMainObjectTabs,
  type MainObjectTabsExtensions,
} from "./main-object-tabs-context";
import {
  createMainObjectTerminalTarget,
  type MainObjectOwner,
  type MainObjectTab,
  type MainObjectTabStore,
} from "./main-object-tabs";
import { useTabsShortcuts } from "./use-tabs-shortcuts";

const ACTIVE_OVERLAY_SELECTOR =
  '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]:not([data-state="closed"]), [role="menu"]:not([data-state="closed"]), [role="listbox"]:not([data-state="closed"]), [data-slot="popover-content"]:not([data-state="closed"])';

function isEditablePanelTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return Boolean(
    target.closest(
      'input, textarea, select, [contenteditable]:not([contenteditable="false"])',
    ),
  );
}

function LiveTicketTabIcon({
  reference,
  fallbackStatus,
}: {
  reference: string;
  fallbackStatus?: string | undefined;
}) {
  const status = useTicket(reference).value?.status ?? fallbackStatus;
  if (status) {
    return <StatusIcon status={status} size={15} decorative />;
  }
  return <Ticket size={15} aria-hidden="true" />;
}

/** Ticket tab icon: shows the live ticket status glyph when available, falling back to a Ticket icon. */
export function TicketTabIcon({
  reference,
  fallbackStatus,
}: {
  reference?: string | undefined;
  fallbackStatus?: string | undefined;
}) {
  const hasReads = useContext(ReadsContext) !== null;
  if (hasReads && reference) {
    return (
      <LiveTicketTabIcon
        reference={reference}
        fallbackStatus={fallbackStatus}
      />
    );
  }
  if (fallbackStatus) {
    return <StatusIcon status={fallbackStatus} size={15} decorative />;
  }
  return <Ticket size={15} aria-hidden="true" />;
}

function defaultTabIcon(tab: MainObjectTab): ReactNode {
  switch (tab.kind) {
    case "attachment":
    case "file":
      return <FileText size={15} />;
    case "record":
      if (tab.recordKind === "ticket") {
        return <TicketTabIcon reference={tab.reference ?? tab.id} />;
      }
      if (tab.recordKind === "plan") return <Layers size={15} />;
      return <FileText size={15} />;
    case "terminal":
      return <Terminal size={15} />;
    case "browser":
      return <Globe size={15} />;
  }
}

function defaultTabTooltip(
  tab: MainObjectTab,
): { content: string; always?: boolean } | undefined {
  switch (tab.kind) {
    case "file":
      return { content: tab.path };
    case "browser": {
      const content = [
        tab.title,
        tab.url && tab.url !== tab.title ? tab.url : "",
        tab.preview ? "Preview" : "",
      ]
        .filter(Boolean)
        .join(" · ");
      return content ? { content, always: true } : undefined;
    }
    case "terminal":
      return tab.cwd ? { content: tab.cwd } : undefined;
    default:
      return undefined;
  }
}

/** Read-only attachment preview stage shared by Ticket and Plan File tabs. */
function AttachmentTabStage({
  tab,
  active,
}: {
  tab: Extract<MainObjectTab, { kind: "attachment" }>;
  active: boolean;
}) {
  const preview = usePreview(tab.target);
  const { file, busy } = preview;
  const stage = useRef<HTMLDivElement>(null);
  const htmlCommands = useRef<HtmlStageCommands>(null);
  const dismissTextFind = useRef<() => boolean>(null);

  useLayoutEffect(() => {
    if (!active) return;
    const host = stage.current?.closest("[data-main-tabs-stage]");
    const dismissReaderLayer = (event: Event) => {
      if (htmlCommands.current?.handleEscape() || dismissTextFind.current?.()) {
        event.preventDefault();
      }
    };
    host?.addEventListener("ticketd:inspector-escape", dismissReaderLayer);
    return () =>
      host?.removeEventListener("ticketd:inspector-escape", dismissReaderLayer);
  }, [active]);

  return (
    <div
      className="main-tab-file-stage"
      onKeyDown={(event) => {
        if (event.defaultPrevented) return;
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          if (htmlCommands.current?.handleEscape()) event.preventDefault();
          return;
        }
        openHtmlFindShortcut(event, htmlCommands.current);
      }}
    >
      {file && (
        <div className="main-tab-file-toolbar">
          {(() => {
            const filePath =
              file.kind === "external_reference"
                ? homeRelative(withoutVerbatim(file.locator))
                : file.original_filename || file.display_name;
            return (
              <Tooltip content={filePath} overflowOnly>
                <span className="main-tab-file-path">
                  {(() => {
                    const cut = Math.max(
                      filePath.lastIndexOf("/"),
                      filePath.lastIndexOf("\\"),
                    );
                    return cut < 0 ? (
                      filePath
                    ) : (
                      <>
                        <span className="main-tab-file-dir">
                          {filePath.slice(0, cut + 1)}
                        </span>
                        {filePath.slice(cut + 1)}
                      </>
                    );
                  })()}
                </span>
              </Tooltip>
            );
          })()}
          <div className="main-tab-file-actions">
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={busy || openBlocked(preview) !== null}
              onClick={() =>
                void preview.action("open the file", () =>
                  attachments.open(file.id),
                )
              }
            >
              Open externally
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={busy || storedBlocked(preview) !== null}
              onClick={() => exportFile(preview, file)}
            >
              Export…
            </Button>
          </div>
        </div>
      )}
      {preview.error && preview.info && !preview.awaited && (
        <FailureState failure={preview.error} />
      )}
      <PreviewStage
        stageRef={stage}
        stageTabIndex={0}
        preview={preview}
        htmlStageCommands={htmlCommands}
        dismissTextFind={dismissTextFind}
        htmlPreviewActive={active}
        onHtmlEscape={() => {
          stage.current?.dispatchEvent(
            new KeyboardEvent("keydown", {
              key: "Escape",
              bubbles: true,
              cancelable: true,
            }),
          );
        }}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
      />
    </div>
  );
}

function renderTabStage(
  owner: MainObjectOwner,
  tab: MainObjectTab,
  active: boolean,
  store: MainObjectTabStore,
  extensions: MainObjectTabsExtensions,
): ReactNode {
  if (tab.kind === "record" && tab.recordKind === "document") {
    return (
      <DocumentTabStage
        documentId={tab.id}
        title={tab.title}
        active={active}
        preview={tab.preview}
        currentTicket={owner.kind === "ticket" ? owner.id : null}
        onKeepPreview={() => store.keep(tab.key)}
        onTitleChange={(nextTitle) => {
          store.update(tab.key, (current) =>
            current.title === nextTitle
              ? current
              : { ...current, title: nextTitle },
          );
        }}
        onOpenDocument={(id, nextTitle) => {
          store.open({
            kind: "record",
            recordKind: "document",
            id,
            title: nextTitle?.trim() || "Document",
          });
        }}
        onClose={() => store.close(tab.key)}
      />
    );
  }
  const custom = extensions.stageRenderers?.[tab.kind];
  if (custom) {
    return custom({ owner, tab, active, store });
  }
  if (tab.kind === "attachment") {
    return <AttachmentTabStage tab={tab} active={active} />;
  }
  return (
    <div className="main-tab-placeholder" role="region" aria-label={tab.title}>
      <p>{tab.title}</p>
    </div>
  );
}

/**
 * Right-hand Tabs panel for Ticket and Plan main objects (and reusable by any
 * main object). Hosts read-only File/Attachment previews today and dispatches
 * `record`, `terminal`, and `browser` tabs through `MainObjectTabsExtensions`.
 */
export function MainObjectTabsPanel({
  owner,
  store,
  open,
  width,
  canvasWidth,
  expanded,
  onWidthChange,
  onToggleExpand,
  onRestoreExpanded,
  onOpenPanel,
}: {
  owner: MainObjectOwner;
  store: MainObjectTabStore;
  open: boolean;
  width: number;
  canvasWidth: number;
  expanded: boolean;
  onWidthChange: (width: number) => void;
  onToggleExpand: () => void;
  onRestoreExpanded?: (() => void) | undefined;
  onOpenPanel: () => void;
}) {
  const { extensions } = useMainObjectTabs();
  const tabState = useSyncExternalStore(store.subscribe, store.snapshot);
  const [panelEl, setPanelEl] = useState<HTMLElement | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const scrollPositions = useRef(new Map<string, number>());

  const ownerKind = owner.kind;
  const ownerId = owner.id;
  const ownerLabel = owner.label;
  const onRestoreOwner = extensions.onRestoreOwner;
  useEffect(() => {
    onRestoreOwner?.({
      owner: {
        kind: ownerKind,
        id: ownerId,
        ...(ownerLabel && { label: ownerLabel }),
      },
      store,
    });
  }, [onRestoreOwner, ownerKind, ownerId, ownerLabel, store]);

  const closedBrowserKeysRef = useRef(new Set<string>());
  const prevBrowserTabsRef = useRef<readonly MainObjectTab[]>([]);

  const closeTabsWithCleanup = useCallback(
    (closing: readonly MainObjectTab[]) => {
      if (closing.length === 0) return;
      for (const tab of closing) {
        if (tab.kind === "browser") {
          closedBrowserKeysRef.current.add(tab.key);
        }
      }
      extensions.onTabsClosed?.({ owner, tabs: closing, store });
    },
    [extensions, owner, store],
  );

  // Close native child webviews for preview Browser tabs replaced by another clicked reference.
  useEffect(() => {
    const currentBrowserKeys = new Set(
      tabState.open
        .filter((tab) => tab.kind === "browser")
        .map((tab) => tab.key),
    );
    const evicted = prevBrowserTabsRef.current.filter(
      (tab) =>
        !currentBrowserKeys.has(tab.key) &&
        !closedBrowserKeysRef.current.has(tab.key),
    );
    for (const key of closedBrowserKeysRef.current) {
      if (!currentBrowserKeys.has(key)) {
        closedBrowserKeysRef.current.delete(key);
      }
    }
    prevBrowserTabsRef.current = tabState.open.filter(
      (tab) => tab.kind === "browser",
    );
    if (evicted.length > 0) {
      extensions.onTabsClosed?.({ owner, tabs: evicted, store });
    }
  }, [extensions, owner, store, tabState.open]);

  useTabsShortcuts({
    enabled: true,
    panelOpen: open,
    hasActiveTab: tabState.open.length > 0,
    tabCount: tabState.open.length,
    onOpenTerminal: () => {
      const current = store.snapshot();
      const activeTerminal = current.open.find(
        (tab) => tab.key === current.active && tab.kind === "terminal",
      );
      const lastTerminal = [...current.open]
        .reverse()
        .find((tab) => tab.kind === "terminal");
      const target = activeTerminal ?? lastTerminal;
      if (target) {
        store.select(target.key);
        onOpenPanel();
        return;
      }
      if (extensions.onOpenTerminal) {
        extensions.onOpenTerminal({ owner, store });
      } else {
        store.open(createMainObjectTerminalTarget(), { keep: true });
      }
      onOpenPanel();
    },
    onNewTerminal: () => {
      if (extensions.onOpenTerminal) {
        extensions.onOpenTerminal({ owner, store });
      } else {
        store.open(createMainObjectTerminalTarget(), { keep: true });
      }
      onOpenPanel();
    },
    onCloseActiveTab: () => {
      const current = store.snapshot();
      const currentActiveKey = current.active ?? current.open[0]?.key ?? null;
      if (!currentActiveKey) return;
      const closing = current.open.filter(
        (tab) => tab.key === currentActiveKey,
      );
      closeTabsWithCleanup(closing);
      store.close(currentActiveKey);
    },
    onSelectTabIndex: (index) => {
      const target = store.snapshot().open[index];
      if (target) {
        store.select(target.key);
      }
    },
  });

  const items = useMemo<TabsPanelItem[]>(() => {
    return tabState.open.map((tab) => {
      const customTooltip = extensions.tabTooltip?.(tab);
      const fallbackTooltip = customTooltip
        ? undefined
        : defaultTabTooltip(tab);
      const tooltip = customTooltip?.content ?? fallbackTooltip?.content;
      const tooltipAlways = customTooltip?.always ?? fallbackTooltip?.always;
      const leadingMenu = extensions.tabLeadingContextMenu?.({
        owner,
        tab,
        store,
      });
      const extraMenu = extensions.tabContextMenu;
      return {
        key: tab.key,
        title: tab.title,
        preview: tab.preview,
        icon: extensions.tabIcon?.(tab) ?? defaultTabIcon(tab),
        ...(tooltip && { tooltip }),
        ...(tooltipAlways && { tooltipAlways }),
        ...(leadingMenu && { leadingContextMenu: leadingMenu }),
        ...(extraMenu && {
          extraContextMenu: () => extraMenu({ owner, tab, store }),
        }),
      };
    });
  }, [tabState.open, extensions, owner, store]);

  const activeKey = tabState.active ?? items[0]?.key ?? null;
  const activeTab =
    tabState.open.find((tab) => tab.key === activeKey) ?? tabState.open[0];

  const saveCurrentScroll = useCallback(() => {
    if (!activeKey || !stageRef.current) return;
    const scroller = stageRef.current.querySelector<HTMLElement>(
      "[data-tab-stage-active] .attachment-preview-stage, [data-tab-stage-active] .document-workspace[data-compact] > .document-main, [data-tab-stage-active] .record-tab-scroll",
    );
    if (scroller) scrollPositions.current.set(activeKey, scroller.scrollTop);
  }, [activeKey]);

  useLayoutEffect(() => {
    if (!open || !activeKey || !stageRef.current) return;
    const saved = scrollPositions.current.get(activeKey);
    if (saved === undefined) return;
    const scroller = stageRef.current.querySelector<HTMLElement>(
      "[data-tab-stage-active] .attachment-preview-stage, [data-tab-stage-active] .document-workspace[data-compact] > .document-main, [data-tab-stage-active] .record-tab-scroll",
    );
    if (scroller) scroller.scrollTop = saved;
  }, [open, activeKey]);

  const handlePanelKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    if (
      event.key !== "Escape" ||
      event.defaultPrevented ||
      event.nativeEvent.isComposing ||
      isEditablePanelTarget(event.target)
    ) {
      return;
    }
    const stage = stageRef.current;
    if (stage) {
      const escapeEvent = new CustomEvent("ticketd:inspector-escape", {
        cancelable: true,
      });
      if (!stage.dispatchEvent(escapeEvent)) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
    }
    if (expanded && !document.querySelector(ACTIVE_OVERLAY_SELECTOR)) {
      event.preventDefault();
      event.stopPropagation();
      (onRestoreExpanded ?? onToggleExpand)();
    }
  };

  useEffect(() => {
    if (!open || !expanded) return;
    const onWindowKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        isEditablePanelTarget(event.target) ||
        document.querySelector(ACTIVE_OVERLAY_SELECTOR)
      ) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      (onRestoreExpanded ?? onToggleExpand)();
    };
    window.addEventListener("keydown", onWindowKeyDown);
    return () => window.removeEventListener("keydown", onWindowKeyDown);
  }, [open, expanded, onRestoreExpanded, onToggleExpand]);

  const newTabControl = extensions.renderNewTabControl?.({
    owner,
    store,
    openPanel: onOpenPanel,
  });

  return (
    <TooltipLayer container={expanded ? panelEl : null}>
      <TabsPanel
        panelRef={setPanelEl}
        onKeyDown={handlePanelKeyDown}
        open={open}
        tabs={items}
        activeKey={activeKey}
        width={width}
        canvasWidth={canvasWidth}
        expanded={expanded}
        onToggleExpand={onToggleExpand}
        onResizeWidth={onWidthChange}
        newTabControl={newTabControl}
        emptyState={extensions.emptyState}
        onSelectTab={(key) => {
          saveCurrentScroll();
          store.select(key);
        }}
        onKeepTab={(key) => store.keep(key)}
        onCloseTab={(key) => {
          const closing = tabState.open.filter((tab) => tab.key === key);
          closeTabsWithCleanup(closing);
          store.close(key);
        }}
        onCloseOtherTabs={(key) => {
          const closing = tabState.open.filter((tab) => tab.key !== key);
          closeTabsWithCleanup(closing);
          store.closeOthers(key);
        }}
        onCloseTabsToRight={(key) => {
          const index = tabState.open.findIndex((tab) => tab.key === key);
          if (index >= 0) {
            closeTabsWithCleanup(tabState.open.slice(index + 1));
          }
          store.closeToRight(key);
        }}
      >
        <div
          ref={stageRef}
          tabIndex={-1}
          className="main-tabs-stage"
          data-main-tabs-stage=""
          onScrollCapture={saveCurrentScroll}
        >
          {open &&
            tabState.open.map((tab) => {
              const isTabActive = activeTab?.key === tab.key;
              return (
                <div
                  key={tab.key}
                  className={isTabActive ? "main-tab-stage-pane" : "hidden"}
                  data-tab-stage-active={isTabActive ? "" : undefined}
                  hidden={!isTabActive}
                  aria-hidden={!isTabActive || undefined}
                  inert={!isTabActive || undefined}
                  role="region"
                  aria-label={tab.title}
                >
                  {renderTabStage(owner, tab, isTabActive, store, extensions)}
                </div>
              );
            })}
        </div>
      </TabsPanel>
    </TooltipLayer>
  );
}
