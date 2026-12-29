import { useEffect, useRef, useState, type RefObject } from "react";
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
type RowAction = RefObject<HTMLButtonElement | null>;
type Dialog = {
  connector: PluginConnector;
  action: "connect" | "disconnect" | "share";
  open: boolean;
};

export function PluginsPage({
  onOpenSourceControl,
  onOpenTicketSources,
  initialLinear = false,
  onBackToPlugins,
}: {
  onOpenSourceControl: () => void;
  onOpenTicketSources?: () => void;
  initialLinear?: boolean;
  onBackToPlugins?: () => void;
}) {
  const [directory, setDirectory] = useState<Directory | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [detailId, setDetailId] = useState<PluginConnector["id"] | null>(
    initialLinear ? "linear" : null,
  );
  const [linearSources, setLinearSources] = useState<
    Awaited<ReturnType<typeof pluginsClient.linearSourceSignIns>>
  >([]);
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
    void pluginsClient.linearSourceSignIns().then(
      (sources) => {
        if (current) setLinearSources(sources);
      },
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [attempt]);

  const connectors =
    directory && "connectors" in directory ? directory.connectors : null;
  const detail = connectors?.find((connector) => connector.id === detailId);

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
      <SettingsPage {...sectionMeta("plugins")} hidden={Boolean(detail)}>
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
        {connectors && !connectors.some(hasSavedSignIn) && <PluginsPicture />}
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
          {connectors && (
            <SettingsList aria-label="Connectors" role="list">
              {connectors.map((connector) => (
                <ConnectorRow
                  key={connector.id}
                  connector={connector}
                  onOpen={(button) => {
                    if (connector.sign_in === "github_cli") {
                      onOpenSourceControl();
                    } else {
                      directoryOpener.current = button;
                      if (
                        hasSavedSignIn(connector) ||
                        (connector.id === "linear" && linearSources.length > 0)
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
      </SettingsPage>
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
  const button = useRef<HTMLButtonElement>(null);
  const github = connector.sign_in === "github_cli";
  const connected = hasSavedSignIn(connector);
  const canOpen = github || connected;
  const menuLabel = `More for ${connector.name}`;
  const open = () => onOpen(button);
  const menu = () => (
    <ConnectorActions
      openLabel={
        github ? "Open in Source Control" : connected ? "Open" : "Connect…"
      }
      openIcon={canOpen ? "ArrowUpRight" : "Plus"}
      onOpen={open}
      onDisconnect={
        connected && connector.sign_in !== "none_required"
          ? () => onDisconnect(button)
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
        title={connector.name}
        description={connectorCaption(connector)}
        detail={
          connector.last_used_at && (
            <time dateTime={connector.last_used_at}>
              Last used {relativeDateTime(connector.last_used_at)}
            </time>
          )
        }
        onOpen={open}
        openControl={
          canOpen ? (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton ref={button} label={menuLabel}>
                  <DesktopIcon name="Ellipsis" />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" aria-label={menuLabel}>
                {menu()}
              </DropdownMenuContent>
            </DropdownMenu>
          ) : (
            <IconButton
              ref={button}
              label={`Connect ${connector.name}`}
              onClick={open}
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
