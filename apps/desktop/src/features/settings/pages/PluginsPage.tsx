import { useEffect, useRef, useState, type RefObject } from "react";
import { EmptyState } from "@/components/ui/empty-state";
import { Button } from "@/components/ui/button";
import { SearchInput } from "@/components/ui/search-input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Plug } from "@/features/settings/icons";
import { InstalledPluginDetails } from "@/features/settings/plugins/InstalledPluginDetails";
import { pluginByline } from "@/features/settings/plugins/plugin-folder-byline";
import {
  PluginFolderDialog,
  PluginFolderDrop,
} from "@/features/settings/plugins/PluginFolderDialog";
import {
  pluginFoldersClient,
  type InstalledPlugin,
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
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { ConnectorDetails } from "@/features/settings/plugins/ConnectorDetails";
import { ShareLinearSignInDialog } from "@/features/settings/plugins/ShareLinearSignInDialog";
import { ConnectorRecoveryCard } from "@/features/settings/plugins/ConnectorRecoveryCard";
import { ConnectorDialog } from "@/features/settings/plugins/ConnectorDialog";
import {
  ConnectorMark,
  PluginsPicture,
} from "@/features/settings/plugins/PluginsPicture";
import { sectionMeta } from "@/features/settings/settings-sections";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { relativeDateTime } from "@/lib/format";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import "@/features/settings/plugins/plugins.css";

function hasSavedSignIn(connector: PluginConnector) {
  return (
    connector.sign_in !== "github_cli" && connector.status !== "disconnected"
  );
}

type Directory =
  { connectors: PluginConnector[] } | { failure: FailureDescription };
type FolderDirectory =
  { folders: InstalledPlugin[] } | { failure: FailureDescription };
type FolderRequest = React.ComponentProps<typeof PluginFolderDialog>["request"];
type Filter = "all" | "connectors" | "plugins";
type RowAction = RefObject<HTMLButtonElement | null>;
type Dialog = {
  connector: PluginConnector;
  action: "connect" | "disconnect" | "share";
  open: boolean;
};

export function PluginsPage({
  onOpenSourceControl,
  folderRevision = 0,
  onFolderReviewChange,
  onOpenTicketSources,
  initialLinear = false,
  onBackToPlugins,
}: {
  folderRevision?: number | undefined;
  onFolderReviewChange?: ((open: boolean) => void) | undefined;
  onOpenSourceControl: () => void;
  onOpenTicketSources?: () => void;
  initialLinear?: boolean;
  onBackToPlugins?: () => void;
}) {
  const [directory, setDirectory] = useState<Directory | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [folderAttempt, setFolderAttempt] = useState(0);
  const [folderDirectory, setFolderDirectory] =
    useState<FolderDirectory | null>(null);
  const [folderDialog, setFolderDialog] = useState<{
    request: FolderRequest;
  } | null>(null);
  const [folderDetail, setFolderDetail] = useState<string | null>(null);
  const [folderFailure, setFolderFailure] = useState<FailureDescription | null>(
    null,
  );
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const addOpener = useRef<HTMLButtonElement>(null);
  const dropOpener = useRef<HTMLButtonElement>(null);
  const folderOpener = useRef<HTMLButtonElement | null>(null);
  const [detailId, setDetailId] = useState<PluginConnector["id"] | null>(
    initialLinear ? "linear" : null,
  );
  const [reviewingInstalled, setReviewingInstalled] = useState(false);
  const reviewingFolder = folderDialog !== null || reviewingInstalled;
  useEffect(() => {
    if (!reviewingFolder) return;
    onFolderReviewChange?.(true);
    return () => onFolderReviewChange?.(false);
  }, [reviewingFolder, onFolderReviewChange]);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const dialogOpener = useRef<HTMLButtonElement>(null);
  const directoryOpener = useRef<RowAction | null>(null);
  const savedAfterDialog = useRef<PluginConnector | null>(null);
  useEffect(() => {
    let current = true;
    void pluginsClient.list().then(
      (connectors) => {
        if (current) setDirectory({ connectors });
      },
      (reason: unknown) => {
        if (current)
          setDirectory({ failure: describeFailure(reason, "load connectors") });
      },
    );
    return () => {
      current = false;
    };
  }, [attempt, folderAttempt, folderRevision]);
  useEffect(() => {
    let current = true;
    void pluginFoldersClient.list().then(
      (folders) => {
        if (current) setFolderDirectory({ folders });
      },
      (reason: unknown) => {
        if (current)
          setFolderDirectory({
            failure: describeFailure(reason, "load plugins"),
          });
      },
    );
    return () => {
      current = false;
    };
  }, [folderAttempt, folderRevision]);

  const connectors =
    directory && "connectors" in directory ? directory.connectors : null;
  const detail = connectors?.find((connector) => connector.id === detailId);
  const linearSources =
    connectors?.find((connector) => connector.id === "linear")
      ?.linear_sources ?? [];
  const folders =
    folderDirectory && "folders" in folderDirectory
      ? folderDirectory.folders
      : null;
  const pluginDetail = folders?.find(
    ({ folder }) => folder.name === folderDetail,
  );
  const showFilters = (connectors?.length ?? 0) + (folders?.length ?? 0) > 8;
  const needle = showFilters ? query.trim().toLowerCase() : "";
  const mode = showFilters ? filter : "all";
  const shownConnectors =
    mode === "plugins"
      ? []
      : connectors?.filter((connector) =>
          [connector.name, connector.plugin_display_name, connector.host].some(
            (value) => value?.toLowerCase().includes(needle),
          ),
        );
  const shownFolders =
    mode === "connectors"
      ? []
      : folders?.filter(({ folder }) =>
          [
            folder.display_name,
            folder.publisher,
            ...folder.servers.map(({ name }) => name),
          ].some((value) => value?.toLowerCase().includes(needle)),
        );
  const noMatches = Boolean(
    needle &&
    connectors &&
    folders &&
    !shownConnectors?.length &&
    !shownFolders?.length,
  );

  function addFolder(button: HTMLButtonElement | null, request: FolderRequest) {
    folderOpener.current = button;
    setFolderFailure(null);
    setFolderDialog({ request });
  }

  function dropFolders(paths: string[]) {
    const folder = paths[0];
    if (paths.length === 1 && folder) addFolder(dropOpener.current, { folder });
    else
      setFolderFailure({
        ...describeFailure(null, "read plugin folders"),
        title: "Choose one plugin folder at a time.",
        sentence: "Drop one folder here or choose it from this computer.",
      });
  }

  function openDialog(
    connector: PluginConnector,
    action: Dialog["action"],
    button: HTMLButtonElement | null,
  ) {
    dialogOpener.current = button;
    setDialog({ connector, action, open: true });
  }

  function closeDialog() {
    setDialog((current) => current && { ...current, open: false });
  }

  function saveConnector(updated: PluginConnector) {
    savedAfterDialog.current = updated;
    closeDialog();
  }

  function finishDialog() {
    setDialog(null);
    const updated = savedAfterDialog.current;
    savedAfterDialog.current = null;
    if (!updated) return;
    setDirectory((current) =>
      current && "connectors" in current
        ? {
            connectors: current.connectors.map((connector) =>
              connector.id === updated.id
                ? { ...connector, ...updated }
                : connector,
            ),
          }
        : current,
    );
    if (updated.status === "disconnected") {
      setDetailId(null);
      requestAnimationFrame(() => directoryOpener.current?.current?.focus());
    } else {
      setDetailId(updated.id);
    }
  }

  return (
    <>
      <SettingsPage
        {...sectionMeta("plugins")}
        hidden={Boolean(detail || pluginDetail)}
      >
        {showFilters && (
          <div className="flex flex-wrap items-center gap-2">
            <SearchInput
              aria-label="Search connectors and plugins"
              placeholder="Search connectors and plugins…"
              value={query}
              onValueChange={setQuery}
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
        {connectors
          ?.filter((connector) => connector.status === "sign_in_again")
          .map((connector) => (
            <ConnectorRecoveryCard
              key={connector.id}
              connector={connector}
              recovery="sign_in_again"
              onConnect={(button) => openDialog(connector, "connect", button)}
            />
          ))}
        {!showFilters && connectors && !connectors.some(hasSavedSignIn) && (
          <PluginsPicture />
        )}
        {noMatches && (
          <EmptyState
            role="status"
            icon={<DesktopIcon name="SearchX" />}
            title={`No connectors or plugins match “${query.trim()}”`}
            description="A plugin can bring a service that isn’t listed here."
            action={
              <Button
                type="button"
                size="sm"
                onClick={(event) => addFolder(event.currentTarget, undefined)}
              >
                Add plugin
              </Button>
            }
          />
        )}
        {mode !== "plugins" &&
        !noMatches &&
        (!needle || shownConnectors?.length) ? (
          <SettingsSection
            title="Connectors"
            caption="Services your agents can use. One sign-in works for every agent."
          >
            {!directory && (
              <p className="text-sm text-muted-foreground" role="status">
                Loading connectors…
              </p>
            )}
            {directory && "failure" in directory && (
              <FailureAlert
                size="compact"
                failure={directory.failure}
                onRetry={() => {
                  setDirectory(null);
                  setAttempt((count) => count + 1);
                }}
              />
            )}
            {shownConnectors && (
              <SettingsList aria-label="Connectors" role="list">
                {shownConnectors.map((connector) => (
                  <ConnectorRow
                    key={connector.id}
                    connector={connector}
                    onOpen={(button) => {
                      if (
                        connector.plugin_changes_pending &&
                        connector.plugin_name
                      ) {
                        folderOpener.current = button.current;
                        setFolderDetail(connector.plugin_name);
                      } else if (connector.sign_in === "github_cli") {
                        onOpenSourceControl();
                      } else {
                        directoryOpener.current = button;
                        if (
                          hasSavedSignIn(connector) ||
                          (connector.id === "linear" &&
                            linearSources.length > 0)
                        )
                          setDetailId(connector.id);
                        else openDialog(connector, "connect", button.current);
                      }
                    }}
                    onDisconnect={(button) => {
                      directoryOpener.current = button;
                      openDialog(connector, "disconnect", button.current);
                    }}
                  />
                ))}
              </SettingsList>
            )}
          </SettingsSection>
        ) : null}
        {mode !== "connectors" &&
        !noMatches &&
        (!needle || shownFolders?.length) ? (
          <SettingsSection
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
            {folderDirectory && "failure" in folderDirectory && (
              <FailureAlert
                size="compact"
                failure={folderDirectory.failure}
                onRetry={() => setFolderAttempt((count) => count + 1)}
              />
            )}
            {shownFolders && shownFolders.length > 0 && (
              <SettingsList aria-label="Your plugins" role="list">
                {shownFolders.map((plugin) => (
                  <InstalledPluginRow
                    key={plugin.folder.name}
                    plugin={plugin}
                    onOpen={(button) => {
                      folderOpener.current = button;
                      setFolderDetail(plugin.folder.name);
                    }}
                  />
                ))}
              </SettingsList>
            )}
            {folderFailure && (
              <FailureAlert size="compact" failure={folderFailure} />
            )}
            <PluginFolderDrop
              enabled={!detail && !pluginDetail && !folderDialog && !dialog}
              opener={dropOpener}
              onChoose={() => addFolder(dropOpener.current, { choice: true })}
              onDrop={dropFolders}
            />
          </SettingsSection>
        ) : null}
      </SettingsPage>
      {pluginDetail && (
        <InstalledPluginDetails
          plugin={pluginDetail}
          onReviewChange={setReviewingInstalled}
          connectors={
            connectors?.filter(
              (connector) => connector.plugin_name === pluginDetail.folder.name,
            ) ?? []
          }
          onChanged={(updated) => {
            if (updated) {
              setFolderDirectory((current) =>
                current && "folders" in current
                  ? {
                      folders: current.folders.map((folder) =>
                        folder.folder.name === updated.folder.name
                          ? updated
                          : folder,
                      ),
                    }
                  : current,
              );
            }
            setFolderAttempt((count) => count + 1);
          }}
          onRemoved={() => {
            setFolderDirectory((current) =>
              current && "folders" in current
                ? {
                    folders: current.folders.filter(
                      (folder) =>
                        folder.folder.name !== pluginDetail.folder.name,
                    ),
                  }
                : current,
            );
            setFolderDetail(null);
            setFolderAttempt((count) => count + 1);
          }}
          onBack={() => {
            setFolderDetail(null);
            requestAnimationFrame(() => folderOpener.current?.focus());
          }}
        />
      )}
      {folderDialog && (
        <PluginFolderDialog
          request={folderDialog.request}
          returnFocus={folderOpener}
          onClose={() => setFolderDialog(null)}
          onAdded={() => setFolderAttempt((count) => count + 1)}
        />
      )}
      {detail && (
        <ConnectorDetails
          key={`${detail.id}-${detail.status}`}
          connector={detail}
          onRefresh={async () => {
            const refreshed = await pluginsClient.list();
            setDirectory((current) =>
              current === directory ? { connectors: refreshed } : current,
            );
          }}
          onBack={() => {
            if (initialLinear) {
              onBackToPlugins?.();
              if (onBackToPlugins) return;
            }
            setDetailId(null);
            requestAnimationFrame(() =>
              directoryOpener.current?.current?.focus(),
            );
          }}
          onReconnect={(button) => openDialog(detail, "connect", button)}
          onDisconnect={(button) => openDialog(detail, "disconnect", button)}
          {...(detail.id === "linear" && {
            ...(onOpenTicketSources && { onOpenTicketSources }),
            ...(linearSources.length > 0 && {
              onShareLinear: (button: HTMLButtonElement) =>
                openDialog(detail, "share", button),
            }),
          })}
        />
      )}
      {dialog?.action === "share" && (
        <ShareLinearSignInDialog
          connector={dialog.connector}
          sources={linearSources}
          open={dialog.open}
          returnFocus={dialogOpener}
          onClose={closeDialog}
          onExitComplete={finishDialog}
          onSaved={saveConnector}
        />
      )}
      {dialog && dialog.action !== "share" && (
        <ConnectorDialog
          action={dialog.action}
          connector={dialog.connector}
          open={dialog.open}
          returnFocus={dialogOpener}
          onClose={closeDialog}
          onExitComplete={finishDialog}
          onSaved={saveConnector}
        />
      )}
    </>
  );
}

function ConnectorRow({
  connector,
  onOpen,
  onDisconnect,
}: {
  connector: PluginConnector;
  onOpen: (button: RowAction) => void;
  onDisconnect: (button: RowAction) => void;
}) {
  const serviceButton = useRef<HTMLButtonElement>(null);
  const actionButton = useRef<HTMLButtonElement>(null);
  const github = connector.sign_in === "github_cli";
  const connected = hasSavedSignIn(connector);
  const canOpen = github || connected || connector.plugin_changes_pending;
  const menuLabel = `More for ${connector.name}`;
  const openService = () => onOpen(serviceButton);
  const openFromAction = () => onOpen(actionButton);
  const menu = () => (
    <ConnectorActions
      openLabel={
        github ? "Open in Source Control" : canOpen ? "Open" : "Connect…"
      }
      openIcon={canOpen ? "ArrowUpRight" : "Plus"}
      onOpen={openFromAction}
      onDisconnect={
        connected &&
        !connector.plugin_changes_pending &&
        (connector.plugin_name || connector.sign_in !== "none_required")
          ? () => onDisconnect(actionButton)
          : undefined
      }
    />
  );

  return (
    <ContextMenuTarget label={menuLabel} menu={menu}>
      <SettingsRow
        role="listitem"
        leading={
          <SettingsRowTile>
            <ConnectorMark id={connector.id} />
          </SettingsRowTile>
        }
        title={
          <button
            className="connector-row-open"
            ref={serviceButton}
            type="button"
            onClick={openService}
          >
            {connector.name}
          </button>
        }
        description={connectorCaptionWithPlugin(connector)}
        detail={
          connector.last_used_at && (
            <time dateTime={connector.last_used_at}>
              Last used {relativeDateTime(connector.last_used_at)}
            </time>
          )
        }
        onOpen={openService}
        openControl={
          canOpen ? (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton ref={actionButton} label={menuLabel}>
                  <DesktopIcon name="Ellipsis" />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" aria-label={menuLabel}>
                {menu()}
              </DropdownMenuContent>
            </DropdownMenu>
          ) : (
            <IconButton
              ref={actionButton}
              label={`Connect ${connector.name}`}
              onClick={openFromAction}
            >
              <DesktopIcon name="Plus" />
            </IconButton>
          )
        }
      />
    </ContextMenuTarget>
  );
}

function ConnectorActions({
  openLabel,
  openIcon,
  onOpen,
  onDisconnect,
}: {
  openLabel: string;
  openIcon: "ArrowUpRight" | "Plus";
  onOpen: () => void;
  onDisconnect: (() => void) | undefined;
}) {
  const { Item, Separator } = useMenuParts();
  return (
    <>
      <Item onSelect={onOpen}>
        <DesktopIcon name={openIcon} />
        {openLabel}
      </Item>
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

function connectorCaptionWithPlugin(connector: PluginConnector) {
  const caption = connectorCaption(connector);
  if (!connector.plugin_display_name) return caption;
  const plugin = `From ${connector.plugin_display_name}`;
  if (connector.plugin_changes_pending) return `Stopped · ${plugin}`;
  return caption === plugin ? caption : `${caption} · ${plugin}`;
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
  if (connector.status === "sign_in_again") return "Sign-in ended";
  if (connector.status === "keychain_locked") return "Keychain locked";
  if (connector.status === "unavailable")
    return "Can’t reach this computer’s keychain";
  return connector.account?.name ?? connector.description;
}

function InstalledPluginRow({
  plugin,
  onOpen,
}: {
  plugin: InstalledPlugin;
  onOpen: (button: HTMLButtonElement | null) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  return (
    <SettingsRow
      role="listitem"
      leading={
        <SettingsRowTile>
          <Plug size={18} />
        </SettingsRowTile>
      }
      title={plugin.folder.display_name}
      description={
        plugin.removal_pending
          ? "Removal pending"
          : plugin.changes_pending
            ? "Stopped · Review changes"
            : pluginByline(plugin.folder)
      }
      detail={plugin.folder.servers
        .flatMap(({ name, tickets }) =>
          tickets ? [name, tickets.place] : [name],
        )
        .join(" · ")}
      onOpen={() => onOpen(button.current)}
      openControl={
        <IconButton
          ref={button}
          label={`Open ${plugin.folder.display_name}`}
          onClick={() => onOpen(button.current)}
        >
          <DesktopIcon name="ChevronRight" />
        </IconButton>
      }
    />
  );
}
