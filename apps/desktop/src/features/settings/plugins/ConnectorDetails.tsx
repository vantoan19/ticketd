import { RecentConnectorCalls } from "@/features/settings/plugins/RecentConnectorCalls";
import { useState } from "react";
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
import { useRead, useWrote } from "@/lib/workspace-reads";
import { folderConnectorRecovery } from "./folder-connector-recovery";
import { ConnectorMark } from "./PluginsPicture";
import { ConnectorPermissions } from "./ConnectorPermissions";
import { connectorStatusLabel } from "./connector-status";
import { connectorToolsRead } from "./connector-reads";

const chatExamples = {
  linear: [
    {
      prompt: "Find Linear issues about keyboard shortcuts.",
      requires: [["search_issues"]],
    },
    {
      prompt: "List recent Linear issues.",
      requires: [["list_issues", "ListIssues"]],
    },
    {
      prompt: "Summarize a Linear issue and its comments by issue ID.",
      requires: [["get_issue"], ["list_comments"]],
    },
  ],
  atlassian: [
    {
      prompt: "Find Jira issues about keyboard shortcuts.",
      requires: [["searchJiraIssuesUsingJql"]],
    },
    {
      prompt: "Find the launch brief in Confluence.",
      requires: [["searchConfluence"]],
    },
    {
      prompt: "Summarize a Confluence page and its comments from its link.",
      requires: [["getConfluenceContent"], ["listConfluenceComments"]],
    },
  ],
  notion: [
    {
      prompt: "Find the Notion brief for this project.",
      requires: [["notion-search"]],
    },
    {
      prompt: "Summarize a Notion page from its link.",
      requires: [["notion-fetch"]],
    },
    {
      prompt: "Summarize a Notion page and its comments from its link.",
      requires: [["notion-fetch"], ["notion-get-comments"]],
    },
  ],
};

function ConnectorChatExamples({
  connectorId,
}: {
  connectorId: keyof typeof chatExamples;
}) {
  const tools = useRead(connectorToolsRead, connectorId);
  if (!tools.value) return null;

  const permittedReads = new Set(
    tools.value
      .filter(
        (tool) =>
          tool.kind === "read" && tool.choice !== "block" && !tool.review,
      )
      .map((tool) => tool.tool),
  );
  const examples = chatExamples[connectorId].filter(({ requires }) =>
    requires.every((alternatives) =>
      alternatives.some((tool) => permittedReads.has(tool)),
    ),
  );
  if (!examples.length) return null;

  return (
    <SettingsSection title="Try in a Chat">
      <SettingsList>
        {examples.map(({ prompt }) => (
          <SettingsRow key={prompt} title={prompt} />
        ))}
      </SettingsList>
    </SettingsSection>
  );
}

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
  const canRefresh = status === "keychain_locked" || status === "unavailable";
  const reconnect = status === "sign_in_again";
  const disconnected = status === "disconnected";
  const folderConnector = Boolean(connector.plugin_name);
  const hostedFolderConnector = folderConnector && !connector.program;
  // Folder metadata falls back to the host or server name when no identity was checked.
  const accountName =
    hostedFolderConnector ||
    (folderConnector &&
      connector.account?.name === (connector.host ?? connector.server_name))
      ? null
      : connector.account?.name;
  const accountDetails = connector.account?.details;
  const accountDetailsLabel = folderConnector
    ? "Server URL"
    : connector.id === "atlassian"
      ? "Sites"
      : "Workspace";
  const showPermissions = !recovery && !connector.plugin_changes_pending;
  const showExamples =
    showPermissions && (status === "connected" || status === "session_only");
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

  const checking = recovery?.retry === false;
  const shownFailure =
    disconnected || checking ? null : (failure ?? recovery?.failure);
  const openTicketSource = ticketSource?.open ?? onOpenTicketSources;
  const accountByline =
    !folderConnector && showExamples && accountName
      ? [accountDetails, accountName].filter(Boolean).join(" · ")
      : null;
  let lede = accountByline ?? connector.description;
  if (recovery) {
    lede = recovery.message;
  } else if (reconnect) {
    lede = "Agents can’t use this connector until you sign in again.";
  } else if (disconnected && onShareLinear) {
    lede =
      "You’re signed in to Linear for tickets. Agents can use the same sign-in.";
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
      headerAction={
        connector.plugin_changes_pending || checking ? null : recovery ||
          canRefresh ? (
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
              {reconnect && (
                <DesktopIcon name="LogIn" data-icon="inline-start" />
              )}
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
      {showPermissions && <ConnectorPermissions connectorId={connector.id} />}
      {showExamples &&
        (connector.id === "linear" ||
          connector.id === "notion" ||
          connector.id === "atlassian") && (
          <ConnectorChatExamples connectorId={connector.id} />
        )}
      <RecentConnectorCalls connectorId={connector.id} />
      {openTicketSource && (
        <SettingsSection title="Ticket source">
          <SettingsList>
            <SettingsRow
              leading={
                <DesktopIcon
                  className="mx-1.5"
                  name="CircleDot"
                  size={18}
                  tone="muted"
                />
              }
              title={
                ticketSource?.name ?? "Linear issues can come in as tickets"
              }
              description={ticketSource?.description}
              onOpen={openTicketSource}
              openControl={
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  aria-label={
                    ticketSource
                      ? `Open ${ticketSource.name} in Ticket sources`
                      : undefined
                  }
                  onClick={openTicketSource}
                >
                  Ticket sources
                  <DesktopIcon name="ChevronRight" size={14} tone="muted" />
                </Button>
              }
            />
          </SettingsList>
        </SettingsSection>
      )}
      <SettingsSection title="Details" className="connector-details">
        <SettingsList>
          {accountName && (
            <SettingsRow title="Account" description={accountName} />
          )}
          {accountDetails && connector.id !== "github" && (
            <SettingsRow
              title={accountDetailsLabel}
              description={accountDetails}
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
              connector.plugin_display_name ??
              connector.plugin_name ??
              "ticketd"
            }
          />
          {(folderConnector || connector.sign_in !== "none_required") &&
            !connector.plugin_changes_pending &&
            !disconnected && (
              <SettingsListFooter
                actions={
                  <Button
                    type="button"
                    variant="ghost"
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
