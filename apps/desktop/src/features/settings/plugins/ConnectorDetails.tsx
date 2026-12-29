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
import type { PluginConnector } from "@/lib/api/plugins";
import { ConnectorMark } from "./PluginsPicture";
import { ConnectorPermissions } from "./ConnectorPermissions";

export function ConnectorDetails({
  connector,
  onBack,
  onRefresh,
  onReconnect,
  onDisconnect,
}: {
  connector: PluginConnector;
  onBack: () => void;
  onRefresh: () => Promise<void>;
  onReconnect: (button: HTMLButtonElement) => void;
  onDisconnect: (button: HTMLButtonElement) => void;
}) {
  const { status } = connector;
  const [refreshing, setRefreshing] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const canRefresh = status === "keychain_locked" || status === "unavailable";
  const reconnect = status === "sign_in_again";
  const statusLabel = {
    disconnected: "Disconnected",
    connected: "Connected",
    session_only: "Connected for this session",
    sign_in_again: "Sign-in ended",
    keychain_locked: "Keychain locked",
    unavailable: "Keychain unavailable",
  }[status];
  const folderConnector = Boolean(connector.plugin_name);
  const storageNote = {
    disconnected: "",
    connected:
      "The sign-in stays in this computer’s keychain. It never syncs and agents never see it.",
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
      await onRefresh();
    } catch (reason) {
      setFailure(
        describeFailure(reason, `check the ${connector.name} sign-in`),
      );
    } finally {
      setRefreshing(false);
    }
  }

  return (
    <SettingsDrillIn
      parent="plugins"
      label={connector.name}
      icon={Plug}
      iconContent={<ConnectorMark id={connector.id} />}
      lede={connector.description}
      titleAccessory={
        <StatusLabel
          tone={status === "connected" ? "positive" : "attention"}
          size="caption"
        >
          {statusLabel}
        </StatusLabel>
      }
      headerAction={
        canRefresh ? (
          <Button
            type="button"
            size="sm"
            disabled={refreshing}
            onClick={() => void refresh()}
          >
            Check again
          </Button>
        ) : (
          reconnect && (
            <Button
              type="button"
              size="sm"
              onClick={(event) => onReconnect(event.currentTarget)}
            >
              Sign in again
            </Button>
          )
        )
      }
      onBack={onBack}
      scrollTitleIntoView
    >
      {failure && <FailureAlert size="compact" failure={failure} />}
      <ConnectorPermissions connectorId={connector.id} />
      {connector.uses_browser &&
        (status === "connected" || status === "session_only") && (
          <SettingsSection title="Try in a Chat">
            <SettingsList>
              <SettingsRow title="Find the Linear issues assigned to me." />
              <SettingsRow title="Summarize a Linear project and its latest issues." />
              <SettingsRow title="Draft a Linear issue for me to review." />
            </SettingsList>
          </SettingsSection>
        )}
      <RecentConnectorCalls connector={connector} />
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
          {connector.sign_in === "none_required" ? (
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
                folderConnector
                  ? "Plugin sign-in"
                  : connector.uses_browser
                    ? "Browser"
                    : "API key"
              }
            />
          )}
          {connector.host && (
            <SettingsRow title="Connects to" description={connector.host} />
          )}
          {(folderConnector || connector.sign_in !== "none_required") && (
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
              {connector.sign_in !== "none_required" && storageNote}
            </SettingsListFooter>
          )}
        </SettingsList>
      </SettingsSection>
    </SettingsDrillIn>
  );
}
