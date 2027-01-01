import {
  Fragment,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactElement,
  type ReactNode,
  useMemo,
  type RefObject,
} from "react";
import { EmptyState } from "@/components/ui/empty-state";
import { Button } from "@/components/ui/button";
import { SearchInput } from "@/components/ui/search-input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { droppedPlugin } from "@/features/settings/plugins/plugin-drop";
import { InstalledPluginDetails } from "@/features/settings/plugins/InstalledPluginDetails";
import {
  PluginFolderDialog,
  PluginFolderDrop,
} from "@/features/settings/plugins/PluginFolderDialog";
import {
  pluginFoldersClient,
  type InstalledPlugin,
  type PluginFolderServer,
} from "@/lib/api/plugin-folders";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { useMenuParts } from "@/components/ui/menu-parts";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconTile } from "@/components/ui/icon-tile";
import { StatusLabel } from "@/components/ui/status-label";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import { useNativeFileDrop } from "@/features/attachments/use-native-file-drop";
import { workspaceClient } from "@/lib/api/workspace";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  folderConnectorRecovery,
  programCannotStart,
} from "@/features/settings/plugins/folder-connector-recovery";
import { ConnectorDetails } from "@/features/settings/plugins/ConnectorDetails";
import type { PluginComponentLinks } from "@/features/settings/plugins/PluginFolderContents";
import {
  connectorAccount,
  connectorPage,
  connectorStatusLabel,
} from "@/features/settings/plugins/connector-status";
import { DisconnectConnector } from "@/features/settings/plugins/DisconnectConnector";
import {
  installedConnector,
  savedLinearSource,
  savedPluginSource,
} from "@/features/settings/plugins/plugin-component-targets";
import { ShareLinearSignInDialog } from "@/features/settings/plugins/ShareLinearSignInDialog";
import { ConnectorDialog } from "@/features/settings/plugins/ConnectorDialog";
import {
  ConnectorMark,
  LogoMark,
  PluginsPicture,
} from "@/features/settings/plugins/PluginsPicture";
import {
  sectionMeta,
  type SettingsPageId,
} from "@/features/settings/settings-sections";
import {
  ConnectorLogosContext,
  connectorLogo,
  connectorLogos,
} from "@/features/settings/plugins/connector-logos";
import {
  itemNames,
  sourceTitle,
} from "@/features/settings/plugins/plugin-folder-words";
import { sourceRows } from "@/features/settings/sources/source-rows";
import { useSourceActivity } from "@/features/tickets/source-activity";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { agoInWords, formatDay } from "@/lib/format";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import type { SourceEntry } from "@/lib/api/sources";
import { useRead, useWrote } from "@/lib/workspace-reads";
import {
  connectorDirectoryRead,
  updateConnectorDirectory,
} from "@/features/settings/plugins/connector-reads";

function hasSavedSignIn(connector: PluginConnector) {
  return (
    connector.sign_in !== "github_cli" && connector.status !== "disconnected"
  );
}

type FolderRequest = React.ComponentProps<typeof PluginFolderDialog>["request"];
type Filter = "all" | "connectors" | "plugins";
const filterNames = {
  all: "connectors or plugins",
  connectors: "connectors",
  plugins: "plugins",
} satisfies Record<Filter, string>;
type RowAction = RefObject<HTMLButtonElement | null>;
type Dialog = {
  id: number;
  connector: PluginConnector;
  action: "connect" | "share";
  opener: RowAction;
  open: boolean;
  updated?: PluginConnector;
};

function restoreDirectoryFocus(opener: () => HTMLButtonElement | null) {
  requestAnimationFrame(() => {
    const button = opener();
    if (!button?.isConnected || button.closest("[hidden], [inert]")) return;

    // Settings focuses the revealed page's title. Leave newer focus on its controls alone.
    const active = document.activeElement;
    if (
      active &&
      active !== document.body &&
      !(
        active.matches("h1") &&
        button.closest(".settings-shell")?.contains(active)
      ) &&
      !active.closest("[hidden], [inert]")
    )
      return;
    button.focus();
  });
}

export function PluginsPage({
  onOpenSourceControl,
  folderRevision = 0,
  onFolderReviewChange,
  onOpenTicketSources,
  sources = [],
  onOpenSavedSource,
  initialLinear = false,
  onBackToPlugins,
}: {
  folderRevision?: number | undefined;
  onFolderReviewChange?: ((open: boolean) => void) | undefined;
  onOpenSourceControl: () => void;
  onOpenTicketSources?: () => void;
  sources?: readonly SourceEntry[];
  onOpenSavedSource?: (page: SettingsPageId) => void;
  initialLinear?: boolean;
  onBackToPlugins?: () => void;
}) {
  const {
    value: connectors,
    failure: directoryFailure,
    retry: retryDirectory,
  } = useRead(connectorDirectoryRead, null);
  const { sources: sourceHealth, pausedProgramConnections } =
    useSourceActivity();
  const wrote = useWrote();
  const [folderAttempt, setFolderAttempt] = useState(0);
  const [folders, setFolders] = useState<InstalledPlugin[]>();
  const [folderReadFailure, setFolderReadFailure] =
    useState<FailureDescription | null>(null);
  const [folderDialog, setFolderDialog] = useState<{
    request: FolderRequest;
    opener: RowAction;
    replacing: InstalledPlugin | undefined;
  } | null>(null);
  const [folderDetail, setFolderDetail] = useState<string | null>(null);
  const [folderFailure, setFolderFailure] = useState<FailureDescription | null>(
    null,
  );
  const [pageFailure, setPageFailure] = useState<FailureDescription | null>(
    null,
  );
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const addOpener = useRef<HTMLButtonElement>(null);
  const dropOpener = useRef<HTMLButtonElement>(null);
  const installedList = useRef<HTMLUListElement>(null);
  const [overInstalledList, setOverInstalledList] = useState(false);
  const folderOpener = useRef<HTMLButtonElement | null>(null);
  const [detailId, setDetailId] = useState<PluginConnector["id"] | null>(
    initialLinear ? "linear" : null,
  );
  const [reviewingInstalled, setReviewingInstalled] = useState(false);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  // Keep command requests queued until the current Settings dialog exits.
  const modalPending =
    folderDialog !== null || reviewingInstalled || dialog !== null;
  useEffect(() => {
    if (!modalPending) return;
    onFolderReviewChange?.(true);
    return () => onFolderReviewChange?.(false);
  }, [modalPending, onFolderReviewChange]);
  const dialogVersion = useRef(0);
  const afterDialogExit = useRef<(() => void) | null>(null);
  const directoryOpener = useRef<RowAction | null>(null);
  const componentOpener = useRef<HTMLButtonElement | null>(null);
  const lastFolderRevision = useRef(folderRevision);
  useEffect(() => {
    if (lastFolderRevision.current === folderRevision) return;
    lastFolderRevision.current = folderRevision;
    // A command just added a package, possibly behind a filtered directory.
    setQuery("");
    setFilter("plugins");
    setDetailId(null);
    setFolderDetail(null);
    void retryDirectory();
  }, [folderRevision, retryDirectory]);

  useEffect(() => {
    let current = true;
    void pluginFoldersClient.list().then(
      (folders) => {
        if (!current) return;
        setFolders(folders);
        setFolderReadFailure(null);
      },
      (reason: unknown) => {
        if (current)
          setFolderReadFailure(describeFailure(reason, "load plugins"));
      },
    );
    return () => {
      current = false;
    };
  }, [folderAttempt, folderRevision]);

  const detail = connectors?.find((connector) => connector.id === detailId);
  const linearSources =
    connectors?.find((connector) => connector.id === "linear")
      ?.linear_sources ?? [];
  const pluginDetail = folders?.find(
    ({ folder }) => folder.name === folderDetail,
  );
  const connectorPlugin = detail?.plugin_name
    ? folders?.find(({ folder }) => folder.name === detail.plugin_name)
    : undefined;
  const connectorServer = connectorPlugin?.folder.servers.find(
    (server) => server.name === detail?.server_name,
  );
  const connectorSource =
    detail?.id === "linear"
      ? sourceLink(savedLinearSource(sources))
      : detail &&
          connectorPlugin &&
          connectorServer &&
          installedConnector(
            connectorPlugin,
            connectorServer,
            connectors ?? [],
          ) === detail
        ? sourceLink(
            savedPluginSource(connectorPlugin, connectorServer, sources),
            connectorPlugin.changes_pending || programCannotStart(detail),
          )
        : undefined;
  const ticketNoun =
    detail?.id === "linear"
      ? "Linear issues"
      : connectorServer?.tickets && sourceTitle(connectorServer.tickets);
  const showFilters = (connectors?.length ?? 0) + (folders?.length ?? 0) > 8;
  const needle = showFilters ? query.trim().toLowerCase() : "";
  const mode = showFilters ? filter : "all";
  const shownConnectors =
    mode === "plugins"
      ? []
      : connectors
          ?.filter((connector) =>
            [
              connector.name,
              connector.plugin_display_name,
              connector.host,
            ].some((value) => value?.toLowerCase().includes(needle)),
          )
          .sort(
            (a, b) =>
              connectorPriority(a) - connectorPriority(b) ||
              a.name.localeCompare(b.name),
          );
  const shownFolders =
    mode === "connectors"
      ? []
      : folders?.filter(({ folder, connectors }) =>
          [
            folder.display_name,
            folder.publisher,
            ...folder.servers.flatMap(({ name, tickets }) => [
              name,
              connectors?.[name]?.name,
              tickets && itemNames(tickets).many,
            ]),
          ].some((value) => value?.toLowerCase().includes(needle)),
        );
  const showConnectors =
    mode !== "plugins" &&
    (!needle || !connectors || directoryFailure || shownConnectors?.length);
  const showFolders =
    mode !== "connectors" &&
    (!needle || !folders || folderReadFailure || shownFolders?.length);
  const waiting = useWaitingDelay(
    (mode !== "plugins" && !connectors && !directoryFailure) ||
      (mode !== "connectors" && !folders && !folderReadFailure),
  );

  function addFolder(button: HTMLButtonElement | null, request: FolderRequest) {
    setFolderFailure(null);
    setFolderDialog({
      request,
      opener: { current: button },
      replacing: pluginDetail,
    });
  }

  function dropFolders(paths: string[]) {
    const folder = droppedPlugin(paths);
    if (typeof folder === "string")
      addFolder((folders?.length ? addOpener : dropOpener).current, { folder });
    else setFolderFailure(folder);
  }

  const canDrop = !detail && !pluginDetail && !folderDialog && !dialog;
  useNativeFileDrop(
    installedList,
    canDrop && Boolean(shownFolders?.length),
    dropFolders,
    setOverInstalledList,
  );

  async function showFolder(plugin: InstalledPlugin) {
    setFolderFailure(null);
    try {
      await workspaceClient.reveal(plugin.origin);
    } catch (reason) {
      setFolderFailure(describeFailure(reason, "open the plugin folder"));
    }
  }

  async function openPage(name: string, url: string) {
    setPageFailure(null);
    try {
      await workspaceClient.openLink(url);
    } catch (reason) {
      setPageFailure(describeFailure(reason, `open ${name}`));
    }
  }

  function runConnectorAction(
    connector: PluginConnector,
    run: (current: PluginConnector) => void,
  ) {
    if (dialog?.open) return;
    const updated = dialog?.updated;
    const start = () => run(updated?.id === connector.id ? updated : connector);
    // The exit can finish before React draws it. Waiting then would hold this action until some
    // later dialog closes.
    const exiting = dialog?.id === dialogVersion.current;
    if (exiting) afterDialogExit.current = start;
    else start();
  }

  function startDialog(
    connector: PluginConnector,
    action: Dialog["action"],
    button: HTMLButtonElement | null,
  ) {
    dialogVersion.current += 1;
    setDialog({
      id: dialogVersion.current,
      connector,
      action,
      opener: { current: button },
      open: true,
    });
  }

  function openDialog(
    connector: PluginConnector,
    action: Dialog["action"],
    button: HTMLButtonElement | null,
  ) {
    runConnectorAction(connector, (current) => {
      if (
        action === "connect" &&
        current !== connector &&
        hasSavedSignIn(current)
      ) {
        setDetailId(current.id);
      } else {
        startDialog(current, action, button);
      }
    });
  }

  function openConnector(connector: PluginConnector, button: RowAction) {
    runConnectorAction(connector, (current) => {
      if (current.plugin_changes_pending && current.plugin_name) {
        if (folderReadFailure) {
          setFolderAttempt((count) => count + 1);
          return;
        }
        folderOpener.current = button.current;
        setFolderDetail(current.plugin_name);
      } else if (current.sign_in === "github_cli") {
        onOpenSourceControl();
      } else {
        directoryOpener.current = button;
        if (
          hasSavedSignIn(current) ||
          (current.id === "linear" && linearSources.length > 0)
        ) {
          setDetailId(current.id);
        } else {
          startDialog(current, "connect", button.current);
        }
      }
    });
  }

  function closeDialog(id: number, updated?: PluginConnector) {
    setDialog((current) =>
      current?.id === id && current.open
        ? { ...current, open: false, ...(updated && { updated }) }
        : current,
    );
  }

  function closeConnectorDetail() {
    const opener = componentOpener.current;
    componentOpener.current = null;
    setDetailId(null);
    restoreDirectoryFocus(
      () => opener ?? directoryOpener.current?.current ?? null,
    );
  }

  function sourceLink(entry: SourceEntry | undefined, stopped = false) {
    if (!entry || !onOpenSavedSource) return;
    const [row] = sourceRows(
      [entry],
      sourceHealth,
      null,
      undefined,
      pausedProgramConnections,
    );
    if (!row) return;
    const last = sourceHealth.find(
      ({ connection_id }) => connection_id === entry.saved?.id,
    )?.last_refreshed_at;
    const refreshed =
      stopped && last ? `Last refreshed ${formatDay(last)}` : row.refreshed;
    return {
      name: row.name,
      description: [row.bringsIn, refreshed].filter(Boolean).join(" · "),
      status: stopped ? "Stopped" : row.status,
      open: () => onOpenSavedSource(row.id),
    };
  }

  function componentLinks(
    plugin: InstalledPlugin,
    server: PluginFolderServer,
  ): PluginComponentLinks {
    const connector = installedConnector(plugin, server, connectors ?? []);
    const recovery = connector && folderConnectorRecovery(connector);
    const stopped = plugin.changes_pending || connector?.plugin_changes_pending;
    const waits = stopped || recovery?.retry;
    const source = sourceLink(
      savedPluginSource(plugin, server, sources),
      plugin.changes_pending || (connector && programCannotStart(connector)),
    );
    return {
      ...(connector && {
        connector: {
          name: connector.name,
          status: waits
            ? "Stopped"
            : (recovery?.status ?? connectorStatusLabel[connector.status]),
          tone:
            waits || connector.status === "disconnected"
              ? "neutral"
              : !recovery && connector.status === "connected"
                ? "positive"
                : "attention",
          onOpen: (button) => {
            componentOpener.current = button;
            setDetailId(connector.id);
          },
        },
      }),
      ...(source && {
        source: {
          ...source,
          tone:
            source.status === "Connected"
              ? "positive"
              : source.status === "Needs sign-in" ||
                  source.status === "Unavailable"
                ? "attention"
                : "neutral",
          onOpen: source.open,
        },
      }),
    };
  }

  function finishDialog(closing: Dialog) {
    if (closing.id !== dialogVersion.current) return;
    dialogVersion.current += 1;
    setDialog(null);
    const nextAction = afterDialogExit.current;
    afterDialogExit.current = null;
    const { updated } = closing;
    if (updated) {
      void wrote({ fills: [updateConnectorDirectory(updated)] });
      if (!nextAction) setDetailId(updated.id);
    }
    nextAction?.();
  }

  function showDisconnected(updated: PluginConnector) {
    void wrote({ fills: [updateConnectorDirectory(updated)] });
  }

  const logos = useMemo(() => connectorLogos(folders ?? []), [folders]);

  function renderConnectorDialog(current: Dialog) {
    const props = {
      connector: current.connector,
      open: current.open,
      returnFocus: current.opener,
      onClose: () => closeDialog(current.id),
      onExitComplete: () => finishDialog(current),
      onSaved: (updated: PluginConnector) => closeDialog(current.id, updated),
    };
    return current.action === "share" ? (
      <ShareLinearSignInDialog
        key={current.id}
        sources={linearSources}
        {...props}
      />
    ) : (
      <ConnectorDialog key={current.id} {...props} />
    );
  }

  return (
    <ConnectorLogosContext value={logos}>
      <SettingsPage
        {...sectionMeta("plugins")}
        hidden={Boolean(detail || pluginDetail)}
      >
        {showFilters && (
          <div className="plugin-directory-filter">
            <SearchInput
              aria-label="Search connectors and plugins"
              placeholder="Search connectors and plugins…"
              value={query}
              onValueChange={setQuery}
              variant="filled"
              fill
            />
            <SegmentedControl
              aria-label="Show"
              value={filter}
              onValueChange={setFilter}
              options={[
                { value: "all", label: "All" },
                { value: "connectors", label: "Connectors" },
                { value: "plugins", label: "Plugins" },
              ]}
            />
          </div>
        )}
        {!showFilters &&
          connectors &&
          folders?.length === 0 &&
          !connectors.some(hasSavedSignIn) && <PluginsPicture />}
        <WaitingGate when={waiting}>
          <p className="plugin-read-message" role="status">
            Loading plugins…
          </p>
        </WaitingGate>
        {!showConnectors && !showFolders && (
          <EmptyState
            role="status"
            icon={<DesktopIcon name="SearchX" size={20} />}
            className="wrap-anywhere"
            title={`No ${filterNames[mode]} match “${query.trim()}”`}
            description="A plugin can bring a service that isn’t listed here."
            action={
              <Button
                type="button"
                size="compact"
                variant="outline"
                onClick={(event) => addFolder(event.currentTarget, undefined)}
              >
                <DesktopIcon name="Plus" /> Add plugin
              </Button>
            }
          />
        )}
        {showConnectors ? (
          <SettingsSection
            className="plugin-directory-section"
            title="Connectors"
            caption="Services your agents can use. One sign-in works for every agent."
          >
            {directoryFailure && (
              <FailureAlert
                size="compact"
                failure={directoryFailure}
                onRetry={retryDirectory}
              />
            )}
            {pageFailure && (
              <FailureAlert size="compact" failure={pageFailure} />
            )}
            {shownConnectors && (
              <ul
                className="plugin-directory"
                aria-label="Connectors"
                role="list"
              >
                {shownConnectors.map((connector) => (
                  <ConnectorRow
                    key={connector.id}
                    connector={connector}
                    reviewFailed={Boolean(folderReadFailure)}
                    bringsTickets={
                      connector.id === "linear" &&
                      Boolean(savedLinearSource(sources))
                    }
                    onOpen={(button) => openConnector(connector, button)}
                    onOpenPage={(url) => void openPage(connector.name, url)}
                    onReconnect={(button, opener) => {
                      directoryOpener.current = button;
                      openDialog(connector, "connect", opener);
                    }}
                    onDisconnected={showDisconnected}
                  />
                ))}
              </ul>
            )}
          </SettingsSection>
        ) : null}
        {showFolders ? (
          <SettingsSection
            className="plugin-directory-section"
            title="Your plugins"
            caption="Packages that bring connectors and ticket sources."
            actions={
              folders &&
              folders.length > 0 && (
                <Button
                  ref={addOpener}
                  type="button"
                  size="sm"
                  variant="outline"
                  onClick={(event) => addFolder(event.currentTarget, undefined)}
                >
                  <DesktopIcon name="Plus" /> Add plugin
                </Button>
              )
            }
          >
            {folderReadFailure && (
              <FailureAlert
                size="compact"
                failure={folderReadFailure}
                onRetry={() => setFolderAttempt((count) => count + 1)}
              />
            )}
            {shownFolders && shownFolders.length > 0 && (
              <ul
                ref={installedList}
                className="installed-plugin-list"
                aria-label="Your plugins"
                role="list"
                data-over={(canDrop && overInstalledList) || undefined}
              >
                {shownFolders.map((plugin) => (
                  <InstalledPluginRow
                    key={plugin.folder.name}
                    plugin={plugin}
                    connectors={
                      connectors?.filter(
                        (connector) =>
                          connector.plugin_name === plugin.folder.name,
                      ) ?? null
                    }
                    onShowFolder={() => void showFolder(plugin)}
                    onOpen={(button) => {
                      folderOpener.current = button;
                      setFolderDetail(plugin.folder.name);
                    }}
                  />
                ))}
              </ul>
            )}
            {folderFailure && (
              <FailureAlert size="compact" failure={folderFailure} />
            )}
            {folders?.length === 0 && (
              <PluginFolderDrop
                enabled={canDrop}
                opener={dropOpener}
                onChoose={(choice, button) => addFolder(button, { choice })}
                onDrop={dropFolders}
              />
            )}
          </SettingsSection>
        ) : null}
      </SettingsPage>
      {pluginDetail && (
        <InstalledPluginDetails
          plugin={pluginDetail}
          hidden={Boolean(detail)}
          componentLinks={(server) => componentLinks(pluginDetail, server)}
          onReviewChange={setReviewingInstalled}
          onChooseBundle={(button) => addFolder(button, { choice: "bundle" })}
          connectors={
            connectors?.filter(
              (connector) => connector.plugin_name === pluginDetail.folder.name,
            ) ?? []
          }
          onChanged={(updated) => {
            if (updated) {
              setFolders((current) =>
                current?.map((folder) =>
                  folder.folder.name === updated.folder.name ? updated : folder,
                ),
              );
            }
            setFolderAttempt((count) => count + 1);
            void wrote();
          }}
          onRemoved={() => {
            setFolders((current) =>
              current?.filter(
                (folder) => folder.folder.name !== pluginDetail.folder.name,
              ),
            );
            void wrote();
            setFolderDetail(null);
            setQuery("");
            setFolderAttempt((count) => count + 1);
            restoreDirectoryFocus(
              () => addOpener.current ?? dropOpener.current,
            );
          }}
          onBack={() => {
            setFolderDetail(null);
            restoreDirectoryFocus(() => folderOpener.current);
          }}
        />
      )}
      {folderDialog && (
        <PluginFolderDialog
          request={folderDialog.request}
          returnFocus={folderDialog.opener}
          replacing={folderDialog.replacing}
          onClose={() => setFolderDialog(null)}
          onAdded={() => {
            if (needle || mode === "connectors") {
              setQuery("");
              setFilter("plugins");
              restoreDirectoryFocus(
                () => addOpener.current ?? dropOpener.current,
              );
            }
            setFolderAttempt((count) => count + 1);
            void wrote();
          }}
        />
      )}
      {detail && (
        <ConnectorDetails
          key={`${detail.id}-${detail.status}`}
          connector={detail}
          onRefresh={retryDirectory}
          directoryFailure={directoryFailure}
          onBack={() => {
            if (initialLinear) {
              onBackToPlugins?.();
              if (onBackToPlugins) return;
            }
            closeConnectorDetail();
          }}
          onReconnect={(button) => openDialog(detail, "connect", button)}
          onDisconnected={(updated) => {
            showDisconnected(updated);
            closeConnectorDetail();
          }}
          {...(connectorPlugin && {
            onOpenPlugin: () => {
              setDetailId(null);
              setFolderDetail(connectorPlugin.folder.name);
            },
          })}
          {...(connectorSource && {
            ticketSource: {
              ...connectorSource,
              tickets: ticketNoun ?? connectorSource.name,
            },
          })}
          {...(detail.id === "linear" && {
            ...(onOpenTicketSources && { onOpenTicketSources }),
            ...(linearSources.length > 0 && {
              onShareLinear: (button: HTMLButtonElement) =>
                openDialog(detail, "share", button),
            }),
          })}
        />
      )}
      {dialog && renderConnectorDialog(dialog)}
    </ConnectorLogosContext>
  );
}

function connectorPriority(connector: PluginConnector) {
  if (!connector.plugin_changes_pending && connector.status === "sign_in_again")
    return 0;
  return connector.status === "disconnected" ? 2 : 1;
}

/** "Used 12 min ago", "Used yesterday", "Used Dec 22" */
function lastUsed(at: string) {
  return `Used ${agoInWords(at).replace("Yesterday", "yesterday")}`;
}

function useDirectoryMenu(primary: RowAction, action: RowAction) {
  const contextOpener = useRef(primary);
  /** The button the last menu opened from, for a question it asks next. */
  const opener = useRef<HTMLButtonElement>(null);
  const selection = useRef<(() => void) | null>(null);
  function onOpenChange(open: boolean) {
    if (!open) return;
    selection.current = null;
    opener.current = action.current;
  }
  return {
    contextOpener,
    opener,
    onOpenChange,
    onContextOpenChange(open: boolean) {
      onOpenChange(open);
      if (open) {
        contextOpener.current =
          document.activeElement === action.current ? action : primary;
        opener.current = contextOpener.current.current;
      }
    },
    select(run: () => void) {
      selection.current = run;
    },
    onCloseAutoFocus(event: Event) {
      const run = selection.current;
      selection.current = null;
      if (!run) return;
      // The menu still owns focus while exiting. Open the next surface after it releases focus.
      event.preventDefault();
      run();
    },
  };
}

function ConnectorRow({
  connector,
  reviewFailed,
  bringsTickets,
  onOpen,
  onOpenPage,
  onReconnect,
  onDisconnected,
}: {
  connector: PluginConnector;
  reviewFailed: boolean;
  bringsTickets: boolean;
  onOpen: (button: RowAction) => void;
  /** Opens the service itself in the browser. */
  onOpenPage: (url: string) => void;
  onReconnect: (button: RowAction, opener: HTMLButtonElement) => void;
  onDisconnected: (updated: PluginConnector) => void;
}) {
  const serviceButton = useRef<HTMLButtonElement>(null);
  const actionButton = useRef<HTMLButtonElement>(null);
  const menuActions = useDirectoryMenu(serviceButton, actionButton);
  const [disconnecting, setDisconnecting] = useState(false);
  const disconnected = useRef(false);
  const { requestChat } = useChatRequests();
  const github = connector.sign_in === "github_cli";
  const pending = connector.plugin_changes_pending;
  const stopped = pending || folderConnectorRecovery(connector)?.retry;
  const unread = pending && reviewFailed;
  const expired = !stopped && connector.status === "sign_in_again";
  const signedIn = github
    ? Boolean(connector.account)
    : hasSavedSignIn(connector);
  const hasMenu = signedIn && !stopped && !expired;
  // Connect takes the place of the menu that asked.
  useEffect(() => {
    if (hasMenu || !disconnected.current) return;
    disconnected.current = false;
    restoreDirectoryFocus(() => actionButton.current);
  }, [hasMenu]);
  const menuLabel = `More for ${connector.name}`;
  const openService = () => onOpen(serviceButton);
  const openFromAction = () => onOpen(actionButton);
  const menu = () => (
    <ConnectorActions
      connector={connector}
      onNewChat={() => menuActions.select(() => requestChat({ kind: "new" }))}
      onOpenPage={onOpenPage}
      {...(!github && {
        onDisconnect: () => menuActions.select(() => setDisconnecting(true)),
      })}
    />
  );

  return (
    <ContextMenuTarget
      label={menuLabel}
      menu={menu}
      disabled={!hasMenu}
      onOpenChange={menuActions.onContextOpenChange}
      onCloseAutoFocus={menuActions.onCloseAutoFocus}
    >
      <li className="plugin-directory-row" data-expired={expired || undefined}>
        <DirectoryOpen
          buttonRef={serviceButton}
          label={connector.name}
          icon={<ConnectorMark id={connector.id} />}
          onOpen={openService}
        >
          {unread ? (
            "Stopped · Couldn’t load the plugin"
          ) : stopped ? (
            <StatusLabel tone="neutral">
              Stopped with{" "}
              {connector.plugin_display_name ?? connector.plugin_name}
            </StatusLabel>
          ) : expired ? (
            <span className="plugin-directory-recovery">
              <StatusLabel tone="attention">
                Sign-in ended
                {connector.sign_in_ended_at &&
                  ` ${formatDay(connector.sign_in_ended_at)}`}
              </StatusLabel>
              <span>Agents can’t use it now.</span>
            </span>
          ) : (
            <ConnectorByline connector={connector} />
          )}
        </DirectoryOpen>
        {unread ? (
          <Button
            ref={actionButton}
            type="button"
            size="control"
            onClick={openFromAction}
          >
            Retry
          </Button>
        ) : stopped ? (
          <IconButton
            ref={actionButton}
            size="icon-control"
            label={`Open ${connector.name}`}
            onClick={openFromAction}
          >
            <DesktopIcon name="ChevronRight" tone="muted" />
          </IconButton>
        ) : expired ? (
          <Button
            type="button"
            size="control"
            onClick={(event) => onReconnect(serviceButton, event.currentTarget)}
          >
            <DesktopIcon name="LogIn" />
            Sign in again
          </Button>
        ) : hasMenu ? (
          <DirectoryMenu
            label={menuLabel}
            buttonRef={actionButton}
            menu={menu}
            onOpenChange={menuActions.onOpenChange}
            onCloseAutoFocus={menuActions.onCloseAutoFocus}
            {...(!github && {
              question: (trigger) => (
                <DisconnectConnector
                  connector={connector}
                  bringsTickets={bringsTickets}
                  open={disconnecting}
                  onOpenChange={setDisconnecting}
                  onDisconnected={(updated) => {
                    disconnected.current = true;
                    onDisconnected(updated);
                  }}
                  anchor={trigger}
                  returnFocus={menuActions.opener}
                />
              ),
            })}
          />
        ) : (
          <IconButton
            ref={actionButton}
            size="icon-control"
            label={`Connect ${connector.name}`}
            variant="secondary"
            data-directory-connect=""
            onClick={openFromAction}
          >
            <DesktopIcon name="Plus" />
          </IconButton>
        )}
      </li>
    </ContextMenuTarget>
  );
}

function ConnectorActions({
  connector,
  onNewChat,
  onOpenPage,
  onDisconnect,
}: {
  connector: PluginConnector;
  onNewChat: () => void;
  onOpenPage: (url: string) => void;
  onDisconnect?: () => void;
}) {
  const { Item, Separator } = useMenuParts();
  const page = connectorPage(connector);
  return (
    <>
      <Item onSelect={onNewChat}>
        <DesktopIcon name="MessageSquarePlus" />
        Try it in a Chat
      </Item>
      {page && (
        <Item onSelect={() => onOpenPage(page)}>
          <DesktopIcon name="ExternalLink" />
          Open {connector.name}
        </Item>
      )}
      {onDisconnect && (
        <>
          <Separator />
          <Item onSelect={onDisconnect} variant="destructive">
            <DesktopIcon name="Unplug" />
            Disconnect…
          </Item>
        </>
      )}
    </>
  );
}

/** Who is signed in and when agents last used it, or what a new sign-in opens. */
function ConnectorByline({ connector }: { connector: PluginConnector }) {
  const { account, last_used_at, status } = connector;
  const signedInAs = connector.plugin_name
    ? connectorAccount(connector)
    : (account?.details ?? account?.name);
  const used = last_used_at && (
    <time dateTime={last_used_at}>{lastUsed(last_used_at)}</time>
  );
  const parts: ReactNode[] =
    connector.sign_in === "github_cli"
      ? account
        ? [account.name, "Your gh login"]
        : [
            status === "unavailable"
              ? "Couldn’t check your GitHub CLI login"
              : "Sign in with the GitHub CLI",
          ]
      : folderConnectorRecovery(connector)
        ? ["Checking…"]
        : status === "session_only"
          ? [signedInAs, "Connected for this session"]
          : status === "keychain_locked"
            ? ["Keychain locked"]
            : status === "unavailable"
              ? ["Can’t reach this computer’s keychain"]
              : [signedInAs, used];
  const shown = parts.filter(Boolean);
  if (!shown.length) return connector.description;
  return shown.map((part, index) => (
    <Fragment key={index}>
      {index > 0 && " · "}
      {part}
    </Fragment>
  ));
}

function DirectoryOpen({
  buttonRef,
  label,
  actionLabel = label,
  icon,
  onOpen,
  children,
}: {
  buttonRef: RowAction;
  label: string;
  actionLabel?: string;
  icon: ReactNode;
  onOpen: () => void;
  children: ReactNode;
}) {
  const bylineId = useId();
  return (
    <button
      ref={buttonRef}
      type="button"
      aria-label={actionLabel}
      aria-describedby={bylineId}
      className="connector-row-open"
      onClick={onOpen}
    >
      <IconTile>{icon}</IconTile>
      <span className="plugin-directory-text">
        <span className="plugin-directory-name">{label}</span>
        <span className="plugin-directory-byline" id={bylineId}>
          {children}
        </span>
      </span>
    </button>
  );
}

function DirectoryMenu({
  label,
  buttonRef,
  menu,
  question = (trigger) => trigger,
  onOpenChange,
  onCloseAutoFocus,
}: {
  label: string;
  buttonRef: RowAction;
  menu: () => ReactNode;
  /** A question one of the menu's items asks at its button. */
  question?: (trigger: ReactElement) => ReactNode;
  onOpenChange: (open: boolean) => void;
  onCloseAutoFocus: (event: Event) => void;
}) {
  return (
    <DropdownMenu onOpenChange={onOpenChange}>
      {question(
        <DropdownMenuTrigger asChild>
          <IconButton ref={buttonRef} size="icon-control" label={label}>
            <DesktopIcon name="Ellipsis" />
          </IconButton>
        </DropdownMenuTrigger>,
      )}
      <DropdownMenuContent
        align="end"
        aria-label={label}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        {menu()}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** The plugin's connectors that stay off until the person acts. */
function waitingConnectors(connectors: PluginConnector[] | null) {
  return (
    connectors?.filter(
      (connector) => folderConnectorRecovery(connector)?.retry,
    ) ?? []
  );
}

function stoppedBecause(plugin: InstalledPlugin) {
  if (plugin.name_reserved) return "Its name is reserved";
  return plugin.bundle ? "Choose its new bundle" : "Its files changed";
}

function waitingBecause(waiting: PluginConnector[]) {
  const their = waiting.length > 1;
  const program = their ? "programs" : "program";
  if (waiting.some(({ program_stopped }) => program_stopped))
    return `Its ${program} ${their ? "keep" : "keeps"} crashing`;
  return waiting.some((connector) => connector.program)
    ? `Its ${program} ${their ? "don’t" : "doesn’t"} start`
    : "Its tools need a check";
}

function InstalledPluginRow({
  plugin,
  connectors,
  onOpen,
  onShowFolder,
}: {
  plugin: InstalledPlugin;
  connectors: PluginConnector[] | null;
  onOpen: (button: HTMLButtonElement | null) => void;
  onShowFolder: () => void;
}) {
  const wrote = useWrote();
  const [retrying, setRetrying] = useState(false);
  const [retryFailure, setRetryFailure] = useState<FailureDescription | null>(
    null,
  );
  const button = useRef<HTMLButtonElement>(null);
  const actionButton = useRef<HTMLButtonElement>(null);
  const menuActions = useDirectoryMenu(button, actionButton);
  const { folder } = plugin;
  const stopped = plugin.changes_pending || plugin.removal_pending;
  const waiting = stopped ? [] : waitingConnectors(connectors);
  const canRetry = waiting.length > 0;
  const canReview =
    plugin.changes_pending && !plugin.removal_pending && !plugin.name_reserved;

  async function retry(opener: HTMLButtonElement) {
    if (retrying) return;
    setRetrying(true);
    setRetryFailure(null);
    try {
      for (const { id } of waiting)
        await pluginsClient.retryFolderConnector(id);
      if (document.activeElement === opener) button.current?.focus();
      await wrote();
    } catch (reason) {
      setRetryFailure(describeFailure(reason, "start the plugin program"));
    } finally {
      setRetrying(false);
    }
  }
  const menuLabel = `More for ${folder.display_name}`;
  const menu = (opener: () => RowAction) => (
    <InstalledPluginActions
      onOpen={() => menuActions.select(() => onOpen(opener().current))}
      onShowFolder={plugin.bundle ? undefined : onShowFolder}
    />
  );
  return (
    <ContextMenuTarget
      label={menuLabel}
      menu={() => menu(() => menuActions.contextOpener.current)}
      onOpenChange={menuActions.onContextOpenChange}
      onCloseAutoFocus={menuActions.onCloseAutoFocus}
    >
      <li className="plugin-directory-row installed-plugin-row">
        <DirectoryOpen
          buttonRef={button}
          label={folder.display_name}
          actionLabel={`Open ${folder.display_name}`}
          icon={
            <LogoMark
              logo={plugin.logos?.plugin}
              fallback={<DesktopIcon name="Package" size={18} />}
            />
          }
          onOpen={() => onOpen(button.current)}
        >
          {plugin.removal_pending ? (
            "Removal pending"
          ) : stopped || waiting.length > 0 ? (
            <StatusLabel tone="attention">
              {stopped ? stoppedBecause(plugin) : waitingBecause(waiting)}
            </StatusLabel>
          ) : connectors?.some(folderConnectorRecovery) ? (
            "Checking…"
          ) : (
            (folder.publisher ?? "Publisher not listed")
          )}
        </DirectoryOpen>
        {folder.servers.length > 0 && (
          <span
            className="installed-plugin-brings"
            role="group"
            aria-label="Brings"
          >
            {folder.servers.map(({ name, tickets }) => {
              return (
                <Fragment key={name}>
                  <span>
                    <LogoMark
                      logo={connectorLogo(plugin.logos, name)}
                      size={16}
                      fallback={<DesktopIcon name="Plug" />}
                    />
                    {plugin.connectors?.[name]?.name ?? name}
                  </span>
                  {tickets && (
                    <span>
                      <DesktopIcon name="CircleDot" />
                      {sourceTitle(tickets)}
                    </span>
                  )}
                </Fragment>
              );
            })}
          </span>
        )}
        <div className="installed-plugin-actions">
          {canRetry ? (
            <Button
              type="button"
              size="control"
              aria-label={`Try again for ${folder.display_name}`}
              busy={retrying}
              onClick={(event) => void retry(event.currentTarget)}
            >
              <DesktopIcon name="RefreshCw" size={14} />
              Try again
            </Button>
          ) : canReview ? (
            <Button
              ref={actionButton}
              type="button"
              size="control"
              aria-label={`Review changes to ${folder.display_name}`}
              onClick={() => onOpen(actionButton.current)}
            >
              Review changes
            </Button>
          ) : (
            <DirectoryMenu
              label={menuLabel}
              buttonRef={actionButton}
              menu={() => menu(() => actionButton)}
              onOpenChange={menuActions.onOpenChange}
              onCloseAutoFocus={menuActions.onCloseAutoFocus}
            />
          )}
        </div>
        {!stopped && retryFailure && (
          <FailureAlert
            size="compact"
            className="relative col-span-full"
            failure={retryFailure}
          />
        )}
      </li>
    </ContextMenuTarget>
  );
}

function InstalledPluginActions({
  onOpen,
  onShowFolder,
}: {
  onOpen: () => void;
  onShowFolder: (() => void) | undefined;
}) {
  const { Item } = useMenuParts();
  return (
    <>
      <Item onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" />
        Open
      </Item>
      {onShowFolder && (
        <Item onSelect={onShowFolder}>
          <DesktopIcon name="FolderOpen" />
          Show folder
        </Item>
      )}
    </>
  );
}
