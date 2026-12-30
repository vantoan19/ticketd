import { RecentConnectorCalls } from "@/features/settings/plugins/RecentConnectorCalls";
import { useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Button } from "@/components/ui/button";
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
import { useWrote } from "@/lib/workspace-reads";
import { folderConnectorRecovery } from "./folder-connector-recovery";
import { ConnectorMark } from "./PluginsPicture";
import { ConnectorPermissions } from "./ConnectorPermissions";
import { connectorStatusLabel } from "./connector-status";

const chatExamples = {
  linear: [
    "Find the Linear issues assigned to me.",
    "Summarize a Linear project and its latest issues.",
    "Draft a Linear issue for me to review.",
  ],
  atlassian: [
    "Find the Jira issues about keyboard shortcuts.",
    "Summarize the Confluence launch brief and its comments.",
    "Draft a Jira issue comment for me to review.",
  ],
  notion: [
    "Find the Notion brief for this project.",
    "Summarize the brief and its comments.",
    "Draft the results as a Notion page for me to review.",
  ],
};

export function ConnectorDetails({
  connector,
  onBack,
  onRefresh,
  directoryFailure,
  onReconnect,
  onDisconnect,
  onOpenTicketSources,
  ticketSource,
  onShareLinear,
}: {
  connector: PluginConnector;
  onBack: () => void;
  onRefresh: () => Promise<void>;
  directoryFailure: FailureDescription | null;
  onReconnect: (button: HTMLButtonElement) => void;
  onDisconnect: (button: HTMLButtonElement) => void;
  onOpenTicketSources?: () => void;
  ticketSource?: { name: string; description: string; open: () => void };
  onShareLinear?: (button: HTMLButtonElement) => void;
}) {
  const wrote = useWrote();
  const { status } = connector;
  const recovery = folderConnectorRecovery(connector);
  const [refreshing, setRefreshing] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const examples =
    connector.id === "linear" ||
    connector.id === "notion" ||
    connector.id === "atlassian"
      ? chatExamples[connector.id]
      : [];
  const canRefresh = status === "keychain_locked" || status === "unavailable";
  const reconnect = status === "sign_in_again";
  const disconnected = status === "disconnected";
  const folderConnector = Boolean(connector.plugin_name);
  const noSignIn =
    !connector.uses_browser && connector.sign_in === "none_required";
  const unknownHostedSignIn =
    noSignIn && disconnected && folderConnector && !connector.program;
  const storageNote = {
    disconnected: "",
    connected: connector.program
      ? "The sign-in stays in this computer’s keychain and never syncs. An agent that runs commands could read it, because this plugin is a program."
      : "The sign-in stays in this computer’s keychain. It never syncs and agents never see it.",
    session_only:
      "This computer’s keychain is unavailable. The sign-in lasts until ticketd closes.",
    sign_in_again: "Sign in again to use this connector.",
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

  const shownFailure = disconnected ? null : (failure ?? recovery?.failure);
  const openTicketSource = ticketSource?.open ?? onOpenTicketSources;
  return (
    <SettingsDrillIn
      parent="plugins"
      label={connector.name}
      icon={Plug}
      iconContent={<ConnectorMark id={connector.id} />}
      lede={
        recovery?.message ??
        (disconnected && onShareLinear
          ? "You’re signed in to Linear for tickets. Agents can use the same sign-in."
          : connector.description)
      }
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
      headerAction={
        connector.plugin_changes_pending ? null : recovery || canRefresh ? (
          <Button
            type="button"
            size="sm"
            disabled={refreshing}
            onClick={() => void refresh()}
          >
            {recovery ? "Try again" : "Check again"}
          </Button>
        ) : reconnect || disconnected ? (
          onShareLinear ? (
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
          ) : (
            <Button
              type="button"
              size="sm"
              onClick={(event) => onReconnect(event.currentTarget)}
            >
              {reconnect ? "Sign in again" : "Connect"}
            </Button>
          )
        ) : null
      }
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
      {!recovery && !connector.plugin_changes_pending && (
        <ConnectorPermissions connectorId={connector.id} />
      )}
      {connector.uses_browser &&
        examples.length > 0 &&
        (status === "connected" || status === "session_only") && (
          <SettingsSection title="Try in a Chat">
            <SettingsList>
              {examples.map((example) => (
                <SettingsRow key={example} title={example} />
              ))}
            </SettingsList>
          </SettingsSection>
        )}
      <RecentConnectorCalls connector={connector} />
      {openTicketSource && (
        <SettingsSection title="Ticket source">
          <SettingsList>
            <SettingsRow
              title={
                ticketSource?.name ?? "Linear issues can come in as tickets"
              }
              description={ticketSource?.description}
              openText="Ticket sources"
              {...(ticketSource && {
                openLabel: `Open ${ticketSource.name} in Ticket sources`,
              })}
              onOpen={openTicketSource}
            />
          </SettingsList>
        </SettingsSection>
      )}
      <SettingsSection title="Details">
        <SettingsList>
          {connector.account && (
            <SettingsRow title="Account" description={connector.account.name} />
          )}
          {connector.account?.details && (
            <SettingsRow
              title="Workspace"
              description={connector.account.details}
            />
          )}
          {folderConnector && (
            <SettingsRow
              title="Comes with"
              description={
                connector.plugin_display_name ?? connector.plugin_name
              }
            />
          )}
          {unknownHostedSignIn ? null : noSignIn ? (
            <SettingsRow
              title={
                folderConnector
                  ? "No sign-in required"
                  : "Available in this development build"
              }
            />
          ) : (
            <SettingsRow
              title="Sign-in method"
              description={
                connector.uses_browser
                  ? "Browser"
                  : folderConnector
                    ? "Plugin sign-in"
                    : disconnected && onShareLinear
                      ? "The sign-in your tickets use"
                      : "API key"
              }
            />
          )}
          {connector.host && (
            <SettingsRow title="Connects to" description={connector.host} />
          )}
          {(folderConnector || connector.sign_in !== "none_required") &&
            !connector.plugin_changes_pending &&
            !disconnected && (
              <SettingsListFooter
                actions={
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={(event) => onDisconnect(event.currentTarget)}
                  >
                    Disconnect…
                  </Button>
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
