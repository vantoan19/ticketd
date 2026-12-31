import {
  Fragment,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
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
import { folderConnectorRecovery } from "@/features/settings/plugins/folder-connector-recovery";
import { ConnectorDetails } from "@/features/settings/plugins/ConnectorDetails";
import type { PluginComponentLinks } from "@/features/settings/plugins/PluginFolderContents";
import { connectorStatusLabel } from "@/features/settings/plugins/connector-status";
import {
  installedConnector,
  savedLinearSource,
  savedPluginSource,
} from "@/features/settings/plugins/plugin-component-targets";
import { ShareLinearSignInDialog } from "@/features/settings/plugins/ShareLinearSignInDialog";
import { ConnectorDialog } from "@/features/settings/plugins/ConnectorDialog";
import {
  ConnectorMark,
  PluginsPicture,
} from "@/features/settings/plugins/PluginsPicture";
import {
  sectionMeta,
  type SettingsPageId,
} from "@/features/settings/settings-sections";
import { sourceRows } from "@/features/settings/sources/source-rows";
import { useSourceActivity } from "@/features/tickets/source-activity";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { relativeDateTime } from "@/lib/format";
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
  action: "connect" | "disconnect" | "share";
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
  const afterDialogExit = useRef<((updated?: PluginConnector) => void) | null>(
    null,
  );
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
      : connectorPlugin &&
          connectorServer &&
          installedConnector(
            connectorPlugin,
            connectorServer,
            connectors ?? [],
          ) === detail
        ? sourceLink(
            savedPluginSource(connectorPlugin, connectorServer, sources),
            connectorPlugin.changes_pending,
          )
        : undefined;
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
              tickets?.place,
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

  function runConnectorAction(
    connector: PluginConnector,
    run: (current: PluginConnector) => void,
  ) {
    if (!dialog) {
      run(connector);
    } else if (!dialog.open) {
      afterDialogExit.current = (updated) =>
        run(updated?.id === connector.id ? updated : connector);
    }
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
    return {
      name: row.name,
      description: [row.bringsIn, row.refreshed].filter(Boolean).join(" · "),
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
    const source = sourceLink(
      savedPluginSource(plugin, server, sources),
      plugin.changes_pending,
    );
    return {
      ...(connector && {
        connector: {
          name: connector.name,
          status: stopped
            ? "Stopped"
            : (recovery?.status ?? connectorStatusLabel[connector.status]),
          tone:
            stopped || connector.status === "disconnected"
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
      if (updated.status === "disconnected") {
        if (nextAction) {
          componentOpener.current = null;
          setDetailId(null);
        } else {
          closeConnectorDetail();
        }
      } else if (!nextAction) {
        setDetailId(updated.id);
      }
    }
    nextAction?.(updated);
  }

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
      <ConnectorDialog key={current.id} action={current.action} {...props} />
    );
  }

  return (
    <>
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
            icon={<DesktopIcon name="SearchX" />}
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
                    onOpen={(button) => openConnector(connector, button)}
                    onReconnect={(button, opener) => {
                      directoryOpener.current = button;
                      openDialog(connector, "connect", opener);
                    }}
                    onDisconnect={(button) => {
                      directoryOpener.current = button;
                      openDialog(connector, "disconnect", button.current);
                    }}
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
          onDisconnect={(button) => openDialog(detail, "disconnect", button)}
          {...(connectorSource && { ticketSource: connectorSource })}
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
    </>
  );
}

function connectorPriority(connector: PluginConnector) {
  if (!connector.plugin_changes_pending && connector.status === "sign_in_again")
    return 0;
  return connector.status === "disconnected" ? 2 : 1;
}

function useDirectoryMenu(primary: RowAction, action: RowAction) {
  const contextOpener = useRef(primary);
  const selection = useRef<(() => void) | null>(null);
  function onOpenChange(open: boolean) {
    if (open) selection.current = null;
  }
  return {
    contextOpener,
    onOpenChange,
    onContextOpenChange(open: boolean) {
      onOpenChange(open);
      if (open) {
        contextOpener.current =
          document.activeElement === action.current ? action : primary;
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
  onOpen,
  onReconnect,
  onDisconnect,
}: {
  connector: PluginConnector;
  reviewFailed: boolean;
  onOpen: (button: RowAction) => void;
  onReconnect: (button: RowAction, opener: HTMLButtonElement) => void;
  onDisconnect: (button: RowAction) => void;
}) {
  const serviceButton = useRef<HTMLButtonElement>(null);
  const actionButton = useRef<HTMLButtonElement>(null);
  const menuActions = useDirectoryMenu(serviceButton, actionButton);
  const github = connector.sign_in === "github_cli";
  const connected = hasSavedSignIn(connector);
  const stopped = connector.plugin_changes_pending;
  const expired = !stopped && connector.status === "sign_in_again";
  const canDisconnect =
    connected &&
    !stopped &&
    Boolean(connector.plugin_name || connector.sign_in !== "none_required");
  const menuLabel = `More for ${connector.name}`;
  const openService = () => onOpen(serviceButton);
  const openFromAction = () => onOpen(actionButton);
  const menu = (opener: () => RowAction) => (
    <ConnectorActions
      onOpen={() => menuActions.select(() => onOpen(opener()))}
      onDisconnect={() => menuActions.select(() => onDisconnect(opener()))}
    />
  );

  return (
    <ContextMenuTarget
      label={menuLabel}
      menu={() => menu(() => menuActions.contextOpener.current)}
      disabled={!canDisconnect}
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
          {stopped && reviewFailed ? (
            "Stopped · Couldn’t load the plugin"
          ) : expired ? (
            <span className="plugin-directory-recovery">
              <StatusLabel tone="attention" size="caption">
                Sign-in ended
              </StatusLabel>
              <span>Agents can’t use it now.</span>
            </span>
          ) : (
            <>
              {connectorCaptionWithPlugin(connector)}
              {connector.last_used_at && (
                <>
                  {" · "}
                  <time dateTime={connector.last_used_at}>
                    Used {relativeDateTime(connector.last_used_at)}
                  </time>
                </>
              )}
            </>
          )}
        </DirectoryOpen>
        {stopped ? (
          <Button
            ref={actionButton}
            type="button"
            size="sm"
            onClick={openFromAction}
          >
            {reviewFailed ? "Retry" : "Review changes"}
          </Button>
        ) : expired ? (
          <Button
            type="button"
            size="sm"
            onClick={(event) => onReconnect(serviceButton, event.currentTarget)}
          >
            <DesktopIcon name="LogIn" />
            Sign in again
          </Button>
        ) : canDisconnect ? (
          <DirectoryMenu
            label={menuLabel}
            buttonRef={actionButton}
            menu={() => menu(() => actionButton)}
            onOpenChange={menuActions.onOpenChange}
            onCloseAutoFocus={menuActions.onCloseAutoFocus}
          />
        ) : github || connected ? (
          <IconButton
            ref={actionButton}
            label={github ? "Open in Source Control" : `Open ${connector.name}`}
            onClick={openFromAction}
          >
            <DesktopIcon name="ArrowUpRight" />
          </IconButton>
        ) : (
          <IconButton
            ref={actionButton}
            label={`Connect ${connector.name}`}
            variant="secondary"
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
  onOpen,
  onDisconnect,
}: {
  onOpen: () => void;
  onDisconnect: () => void;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      <Item onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" />
        Open
      </Item>
      <Separator />
      <Item onSelect={onDisconnect} variant="destructive">
        <DesktopIcon name="Unplug" />
        Disconnect…
      </Item>
    </>
  );
}

function connectorCaptionWithPlugin(connector: PluginConnector) {
  const caption = connectorCaption(connector);
  if (!connector.plugin_display_name) return caption;
  const plugin = `From ${connector.plugin_display_name}`;
  if (connector.plugin_changes_pending) return `Stopped · ${plugin}`;
  const label = folderConnectorRecovery(connector)?.status ?? caption;
  return label === plugin ? label : `${label} · ${plugin}`;
}

function connectorCaption(connector: PluginConnector) {
  if (connector.sign_in === "github_cli") {
    if (connector.account) return `${connector.account.name} · Your gh login`;
    if (connector.status === "unavailable")
      return "Couldn’t check your GitHub CLI login";
    return "Sign in with the GitHub CLI";
  }
  if (connector.status === "session_only") {
    return connector.account
      ? `${connector.account.name} · Connected for this session`
      : "Connected for this session";
  }
  if (connector.status === "keychain_locked") return "Keychain locked";
  if (connector.status === "unavailable")
    return "Can’t reach this computer’s keychain";
  return connector.account?.name ?? connector.description;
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
  onOpenChange,
  onCloseAutoFocus,
}: {
  label: string;
  buttonRef: RowAction;
  menu: () => ReactNode;
  onOpenChange: (open: boolean) => void;
  onCloseAutoFocus: (event: Event) => void;
}) {
  return (
    <DropdownMenu onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        <IconButton ref={buttonRef} label={label}>
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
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
  const paused = stopped
    ? []
    : (connectors?.filter(
        (connector) => connector.program && connector.program_stopped,
      ) ?? []);
  const pausedConnector = paused.length === 1 ? paused[0] : undefined;
  const canRetry =
    pausedConnector?.status === "connected" ||
    pausedConnector?.status === "session_only";

  async function retry(opener: HTMLButtonElement) {
    if (!canRetry || retrying) return;
    setRetrying(true);
    setRetryFailure(null);
    try {
      await pluginsClient.retryFolderConnector(pausedConnector.id);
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
          icon={<DesktopIcon name="Package" />}
          onOpen={() => onOpen(button.current)}
        >
          {plugin.removal_pending
            ? "Removal pending"
            : plugin.name_reserved
              ? "Stopped · Reserved plugin name"
              : plugin.changes_pending
                ? plugin.bundle
                  ? "Stopped · Choose a new bundle"
                  : "Stopped · Review changes"
                : paused.length
                  ? paused.length === 1
                    ? "Paused · Its program keeps crashing"
                    : "Paused · Its programs keep crashing"
                  : (connectors?.map(folderConnectorRecovery).find(Boolean)
                      ?.status ??
                    folder.publisher ??
                    "Publisher not listed")}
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
                    <DesktopIcon name="Plug" />
                    {plugin.connectors?.[name]?.name ?? name}
                  </span>
                  {tickets && (
                    <span>
                      <DesktopIcon name="CircleDot" />
                      {tickets.place}
                    </span>
                  )}
                </Fragment>
              );
            })}
          </span>
        )}
        <div className="installed-plugin-actions">
          {canRetry && (
            <Button
              type="button"
              variant="outline"
              size="compact"
              aria-label={`Try again for ${pausedConnector.name}`}
              busy={retrying}
              onClick={(event) => void retry(event.currentTarget)}
            >
              Try again
            </Button>
          )}
          <DirectoryMenu
            label={menuLabel}
            buttonRef={actionButton}
            menu={() => menu(() => actionButton)}
            onOpenChange={menuActions.onOpenChange}
            onCloseAutoFocus={menuActions.onCloseAutoFocus}
          />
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
