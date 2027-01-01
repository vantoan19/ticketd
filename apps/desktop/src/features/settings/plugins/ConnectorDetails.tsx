import { RecentConnectorCalls } from "@/features/settings/plugins/RecentConnectorCalls";
import { useState, type ReactNode } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusLabel } from "@/components/ui/status-label";
import { Plug } from "@/features/settings/icons";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { formatDay } from "@/lib/format";
import { workspaceClient } from "@/lib/api/workspace";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { connectorToolsRead } from "./connector-reads";
import { folderConnectorRecovery } from "./folder-connector-recovery";
import { capitalize } from "./plugin-folder-words";
import { ConnectorMark } from "./PluginsPicture";
import { ConnectorPermissions } from "./ConnectorPermissions";
import { DisconnectConnector } from "./DisconnectConnector";
import {
  connectorAccount,
  connectorPage,
  connectorStatusLabel,
  serviceChangedTools,
  serviceName,
  signInEnded,
  signInMethod,
} from "./connector-status";

export function ConnectorDetails({
  connector,
  onBack,
  onRefresh,
  directoryFailure,
  onReconnect,
  onDisconnected,
  onOpenPlugin,
  onOpenTicketSources,
  ticketSource,
  onShareLinear,
}: {
  connector: PluginConnector;
  onBack: () => void;
  onRefresh: () => Promise<void>;
  directoryFailure: FailureDescription | null;
  onReconnect: (button: HTMLButtonElement) => void;
  onDisconnected: (updated: PluginConnector) => void;
  /** Opens the plugin this connector came with. */
  onOpenPlugin?: () => void;
  onOpenTicketSources?: () => void;
  ticketSource?: {
    /** "Linear issues", "Print jobs" */
    tickets: string;
    name: string;
    description: string;
    open: () => void;
  };
  onShareLinear?: (button: HTMLButtonElement) => void;
}) {
  const wrote = useWrote();
  const { status } = connector;
  const recovery = folderConnectorRecovery(connector);
  const [refreshing, setRefreshing] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const canRefresh = status === "keychain_locked" || status === "unavailable";
  const reconnect = status === "sign_in_again";
  const disconnected = status === "disconnected";
  const folderConnector = Boolean(connector.plugin_name);
  const showPermissions = !recovery && !connector.plugin_changes_pending;
  // An ended sign-in, a locked keychain or no sign-in comes first.
  const usable = status === "connected" || status === "session_only";
  const watchingTools = showPermissions && usable;
  const { value: toolSettings } = useRead(connectorToolsRead, connector.id, {
    active: watchingTools,
  });
  const changedTools = watchingTools
    ? (toolSettings?.filter((tool) => tool.service_changed).length ?? 0)
    : 0;
  const page = connectorPage(connector);
  const noSignIn =
    !connector.uses_browser && connector.sign_in === "none_required";
  const unknownHostedSignIn =
    noSignIn && disconnected && folderConnector && !connector.program;
  const keychainNote = connector.program
    ? "The sign-in stays in this computer’s keychain and never syncs. An agent that runs commands could read it, because this plugin is a program."
    : "The sign-in stays in this computer’s keychain. It never syncs, and agents never see it.";
  const storageNote = {
    disconnected: "",
    connected: keychainNote,
    sign_in_again: keychainNote,
    session_only:
      "This computer’s keychain is unavailable. The sign-in lasts until ticketd closes.",
    keychain_locked:
      "Unlock this computer’s keychain or allow ticketd to access it, then check again.",
    unavailable:
      "Check that this computer’s keychain is running, then check again.",
  }[status];
  async function refresh() {
    setRefreshing(true);
    setFailure(null);
    try {
      if (recovery) {
        await pluginsClient.retryFolderConnector(connector.id);
        await wrote();
      } else {
        await onRefresh();
      }
    } catch (reason) {
      setFailure(
        describeFailure(
          reason,
          recovery?.action ?? `check the ${connector.name} sign-in`,
        ),
      );
    } finally {
      setRefreshing(false);
    }
  }

  async function openPage(url: string) {
    setFailure(null);
    try {
      await workspaceClient.openLink(url);
    } catch (reason) {
      setFailure(describeFailure(reason, `open ${connector.name}`));
    }
  }

  const checking = recovery?.retry === false;
  const shownFailure =
    disconnected || checking ? null : (failure ?? recovery?.failure);
  const openTicketSource = ticketSource?.open ?? onOpenTicketSources;
  let lede = connectorAccount(connector) ?? connector.description;
  if (recovery) {
    lede = recovery.message;
  } else if (reconnect) {
    lede = [
      signInEnded(connector),
      "Agents can’t use it until you sign in again.",
    ]
      .filter(Boolean)
      .join(" ");
  } else if (changedTools > 0) {
    lede = serviceChangedTools(connector, changedTools);
  } else if (disconnected && onShareLinear) {
    lede =
      "You’re signed in to Linear for tickets. Agents can use the same sign-in.";
  }
  const signedIn = noSignIn
    ? "No sign-in needed"
    : disconnected
      ? onShareLinear && "For your tickets only"
      : connector.signed_in_at
        ? `${formatDay(connector.signed_in_at)}, ${signInMethod(connector)}`
        : capitalize(signInMethod(connector));
  let headerAction: ReactNode = null;
  if (connector.plugin_changes_pending || checking) {
    // Its plugin's page has the next step, or the check is already running.
  } else if (recovery || canRefresh) {
    headerAction = (
      <Button
        type="button"
        size="sm"
        disabled={refreshing}
        onClick={() => void refresh()}
      >
        {recovery ? (
          <>
            <DesktopIcon name="RefreshCw" data-icon="inline-start" />
            Try again
          </>
        ) : (
          "Check again"
        )}
      </Button>
    );
  } else if (disconnected && onShareLinear) {
    headerAction = (
      <div
        className="settings-actions"
        role="group"
        aria-label={`${connector.name} sign-in options`}
      >
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={(event) => onReconnect(event.currentTarget)}
        >
          Use another sign-in
        </Button>
        <Button
          type="button"
          size="sm"
          onClick={(event) => onShareLinear(event.currentTarget)}
        >
          Let agents use it
        </Button>
      </div>
    );
  } else if (reconnect || disconnected) {
    headerAction = (
      <Button
        type="button"
        size="sm"
        onClick={(event) => onReconnect(event.currentTarget)}
      >
        {reconnect && <DesktopIcon name="LogIn" data-icon="inline-start" />}
        {reconnect ? "Sign in again" : "Connect"}
      </Button>
    );
  } else if (changedTools > 0) {
    headerAction = (
      <Button
        type="button"
        size="sm"
        onClick={(event) => onReconnect(event.currentTarget)}
      >
        <DesktopIcon name="LogIn" data-icon="inline-start" />
        Connect again
      </Button>
    );
  } else if (page) {
    headerAction = (
      <Button
        type="button"
        size="sm"
        variant="outline"
        onClick={() => void openPage(page)}
      >
        Open {connector.name}
        <DesktopIcon name="ExternalLink" data-icon="inline-end" />
      </Button>
    );
  }

  return (
    <SettingsDrillIn
      parent="plugins"
      label={connector.name}
      icon={Plug}
      iconContent={<ConnectorMark id={connector.id} />}
      lede={lede}
      titleAccessory={
        <StatusLabel
          tone={
            connector.plugin_changes_pending
              ? "neutral"
              : !recovery && status === "connected"
                ? "positive"
                : "attention"
          }
          size="caption"
        >
          {connector.plugin_changes_pending
            ? "Stopped"
            : (recovery?.status ?? connectorStatusLabel[status])}
        </StatusLabel>
      }
      headerAction={headerAction}
      onBack={onBack}
      scrollTitleIntoView
    >
      {directoryFailure && (
        <FailureAlert
          size="compact"
          failure={directoryFailure}
          onRetry={onRefresh}
        />
      )}
      {shownFailure && <FailureAlert size="compact" failure={shownFailure} />}
      {showPermissions && (
        <ConnectorPermissions
          connectorId={connector.id}
          changedBy={usable ? serviceName(connector) : undefined}
        />
      )}
      <RecentConnectorCalls connectorId={connector.id} />
      {openTicketSource && (
        <SettingsSection title="Ticket source">
          <SettingsList>
            <SettingsRow
              className="connector-ticket-source"
              leading={<DesktopIcon name="CircleDot" size={18} />}
              title={
                ticketSource
                  ? `${ticketSource.tickets} come in as tickets`
                  : "Linear issues can come in as tickets"
              }
              description={ticketSource?.description}
              onOpen={openTicketSource}
              openControl={
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  data-ticket-source-open=""
                  aria-label={
                    ticketSource
                      ? `Open ${ticketSource.name} in Ticket sources`
                      : undefined
                  }
                  onClick={openTicketSource}
                >
                  Ticket sources
                  <DesktopIcon name="ChevronRight" size={16} tone="muted" />
                </Button>
              }
            />
          </SettingsList>
        </SettingsSection>
      )}
      <SettingsSection title="Details" className="connector-details">
        <SettingsList>
          {signedIn && !unknownHostedSignIn && (
            <SettingsRow title="Signed in" description={signedIn} />
          )}
          {connector.host && (
            <SettingsRow
              title="Connects to"
              description={
                <code className="wrap-anywhere font-mono">
                  {connector.host}
                </code>
              }
            />
          )}
          <SettingsRow
            title="Comes with"
            description={
              folderConnector ? (
                <button
                  type="button"
                  className="settings-link wrap-anywhere text-start"
                  onClick={onOpenPlugin}
                  disabled={!onOpenPlugin}
                >
                  {connector.plugin_display_name ?? connector.plugin_name}
                </button>
              ) : (
                "ticketd"
              )
            }
          />
          {(folderConnector || connector.sign_in !== "none_required") &&
            !connector.plugin_changes_pending &&
            !disconnected && (
              <SettingsListFooter
                actions={
                  <DisconnectConnector
                    connector={connector}
                    choicesAbove={showPermissions}
                    bringsTickets={
                      connector.id === "linear" && Boolean(ticketSource)
                    }
                    open={disconnecting}
                    onOpenChange={setDisconnecting}
                    onDisconnected={onDisconnected}
                    trigger={
                      <Button type="button" variant="ghost" size="sm">
                        Disconnect…
                      </Button>
                    }
                  />
                }
              >
                {!recovery && !noSignIn && storageNote}
              </SettingsListFooter>
            )}
        </SettingsList>
      </SettingsSection>
    </SettingsDrillIn>
  );
}
