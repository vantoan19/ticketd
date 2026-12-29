import { ArtifactTabIcon } from "@/features/artifacts/chat/ArtifactTabIcon";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Suspense,
  lazy,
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
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { useTicket } from "@/features/tickets/open-ticket/use-ticket";
import { attachments } from "@/lib/api/attachments";
import { homeRelative, withoutVerbatim } from "@/lib/paths";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import "@/features/attachments/attachment-preview.css";
const DocumentTabStage = lazy(() =>
  import("./DocumentTabStage").then((module) => ({
    default: module.DocumentTabStage,
  })),
);
import { useChatTabs } from "./chat-tab-items";
import { TabsPanel, type TabsPanelItem } from "./TabsPanel";
import {
  useMainObjectTabs,
  type MainObjectTabsExtensions,
} from "./main-object-tabs-context";
import type { MainObjectOwner, OwnerTab, OwnerTabs } from "./owner-tabs";
import { terminalShortcuts, useOwnerTabsRuntime } from "./owner-tabs-runtime";
import { isEditablePanelTarget } from "./tab-targets";
import { useTabsShortcuts } from "./use-tabs-shortcuts";

const ACTIVE_OVERLAY_SELECTOR =
  '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]:not([data-state="closed"]), [role="menu"]:not([data-state="closed"]), [role="listbox"]:not([data-state="closed"]), [data-slot="popover-content"]:not([data-state="closed"])';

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
  return <DesktopIcon name="Ticket" />;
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
  return <DesktopIcon name="Ticket" />;
}

/** A ticket's reference and its live title, for the All tabs list. */
export function TicketListName({ reference }: { reference: string }) {
  const title = useTicket(reference).value?.title;
  return (
    <>
      <span className="tabs-list-ref">{reference}</span>
      {title}
    </>
  );
}

function defaultTabIcon(tab: OwnerTab): ReactNode {
  switch (tab.kind) {
    case "attachment":
    case "file":
      return <DesktopIcon name="FileText" size={15} />;
    case "record":
      if (tab.recordKind === "artifact") return <ArtifactTabIcon id={tab.id} />;
      if (tab.recordKind === "ticket") {
        return <TicketTabIcon reference={tab.reference ?? tab.id} />;
      }
      if (tab.recordKind === "plan")
        return <DesktopIcon name="Layers" size={15} />;
      return <DesktopIcon name="FileText" size={15} />;
    default:
      return <DesktopIcon name="FileText" size={15} />;
  }
}

function defaultTabTooltip(
  tab: OwnerTab,
): { content: string; always?: boolean } | undefined {
  switch (tab.kind) {
    case "file":
      return { content: tab.path };
    default:
      return undefined;
  }
}

/** Read-only attachment preview stage shared by Ticket and Plan File tabs. */
function AttachmentTabStage({
  tab,
  active,
}: {
  tab: Extract<OwnerTab, { kind: "attachment" }>;
  active: boolean;
}) {
  const current = usePreview(tab.target, undefined, active, {
    currentRequired: false,
  });
  const preview = useHistoricalPreview(current, current.pinned, active);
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
  tab: OwnerTab,
  active: boolean,
  store: OwnerTabs,
  extensions: MainObjectTabsExtensions,
  runtimeStage: (tab: OwnerTab, active: boolean) => ReactNode,
  setTabUnsaved: (key: string, unsaved: boolean) => void,
): ReactNode {
  if (tab.kind === "record" && tab.recordKind === "document") {
    return (
      <Suspense fallback={null}>
        <DocumentTabStage
          documentId={tab.id}
          title={tab.title}
          active={active}
          preview={tab.preview}
          currentTicket={owner.kind === "ticket" ? owner.id : null}
          onKeepPreview={() => store.keep(tab.key)}
          onUnsavedChange={(next) => setTabUnsaved(tab.key, next)}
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
      </Suspense>
    );
  }
  const custom = extensions.stageRenderers?.[tab.kind];
  if (custom) {
    return custom({ owner, tab, active, store });
  }
  const runtime = runtimeStage(tab, active);
  if (runtime) return runtime;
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
  returnTo,
  onWidthChange,
  onToggleExpand,
  onRestoreExpanded,
  onOpenPanel,
}: {
  owner: MainObjectOwner;
  store: OwnerTabs;
  open: boolean;
  width: number;
  canvasWidth: number;
  expanded: boolean;
  returnTo?: string | undefined;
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

  const chatTabs = useChatTabs(owner, store);
  const runtime = useOwnerTabsRuntime({
    owner,
    store,
    plusRows: chatTabs.plusRows,
  });

  useTabsShortcuts({
    enabled: true,
    panelOpen: open,
    hasActiveTab: tabState.open.length > 0,
    tabCount: tabState.open.length,
    ...terminalShortcuts(store, { openPanel: onOpenPanel }),
    onCloseActiveTab: () => {
      const current = store.snapshot();
      const currentActiveKey = current.active ?? current.open[0]?.key ?? null;
      if (currentActiveKey) store.close(currentActiveKey);
    },
    onSelectTabIndex: (index) => {
      const target = store.snapshot().open[index];
      if (target) {
        store.select(target.key);
      }
    },
  });

  const { tabItem, unsaved } = runtime;
  const hasReads = useContext(ReadsContext) !== null;
  const items = useMemo<TabsPanelItem[]>(
    () =>
      tabState.open.map((tab) => {
        const tooltip = defaultTabTooltip(tab);
        return {
          key: tab.key,
          title: tab.title,
          preview: tab.preview,
          icon: defaultTabIcon(tab),
          ...(tab.kind === "record" &&
            tab.recordKind === "ticket" &&
            hasReads && {
              listName: <TicketListName reference={tab.reference ?? tab.id} />,
            }),
          ...(tooltip && {
            tooltip: tooltip.content,
            ...(tooltip.always && { tooltipAlways: true }),
          }),
          ...tabItem(tab),
          ...chatTabs.tabItem(tab),
          ...(unsaved[tab.key] && { mark: "unsaved" as const }),
        };
      }),
    [tabState.open, tabItem, unsaved, hasReads, chatTabs],
  );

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

  const newTabControl =
    extensions.renderNewTabControl?.({
      owner,
      store,
      openPanel: onOpenPanel,
    }) ?? runtime.newTabControl;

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
        returnTo={returnTo}
        // At 480 a board shows only the way back and `+`.
        keepExpand={owner.kind !== "board"}
        onToggleExpand={onToggleExpand}
        onResizeWidth={onWidthChange}
        newTabControl={newTabControl}
        emptyState={extensions.emptyState ?? runtime.emptyState}
        onSelectTab={(key) => {
          saveCurrentScroll();
          store.select(key);
        }}
        onKeepTab={(key) => store.keep(key)}
        onCloseTab={(key) => store.close(key)}
        onCloseOtherTabs={(key) => store.closeOthers(key)}
        onCloseTabsToRight={(key) => store.closeToRight(key)}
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
                  {renderTabStage(
                    owner,
                    tab,
                    isTabActive,
                    store,
                    extensions,
                    runtime.renderStage,
                    runtime.setTabUnsaved,
                  )}
                </div>
              );
            })}
        </div>
      </TabsPanel>
    </TooltipLayer>
  );
}
