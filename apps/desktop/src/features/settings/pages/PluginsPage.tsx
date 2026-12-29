import { useEffect, useRef, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { ConnectorDetails } from "@/features/settings/plugins/ConnectorDetails";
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
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import "@/features/settings/plugins/plugins.css";

function hasSavedSignIn(connector: PluginConnector) {
  return (
    connector.sign_in !== "github_cli" && connector.status !== "disconnected"
  );
}

type Directory =
  { connectors: PluginConnector[] } | { failure: FailureDescription };
type Dialog = {
  connector: PluginConnector;
  action: "connect" | "disconnect";
  open: boolean;
};

export function PluginsPage({
  onOpenSourceControl,
}: {
  onOpenSourceControl: () => void;
}) {
  const [directory, setDirectory] = useState<Directory | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [detailId, setDetailId] = useState<PluginConnector["id"] | null>(null);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const dialogOpener = useRef<HTMLButtonElement>(null);
  const directoryOpener = useRef<HTMLButtonElement>(null);
  const detailAfterDialog = useRef<PluginConnector["id"] | null>(null);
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
    setDirectory((current) =>
      current && "connectors" in current
        ? {
            connectors: current.connectors.map((connector) =>
              connector.id === updated.id ? updated : connector,
            ),
          }
        : current,
    );
    if (updated.status === "disconnected") {
      dialogOpener.current = directoryOpener.current;
      setDetailId(null);
    } else if (updated.uses_browser) {
      directoryOpener.current ??= dialogOpener.current;
      detailAfterDialog.current = updated.id;
    }
    closeDialog();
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
              {connectors.map((connector) => {
                const github = connector.sign_in === "github_cli";
                const saved = hasSavedSignIn(connector);
                const action = github
                  ? "Source Control"
                  : saved
                    ? "Open"
                    : "Connect";
                return (
                  <SettingsRow
                    key={connector.id}
                    role="listitem"
                    leading={
                      <SettingsRowTile>
                        <ConnectorMark id={connector.id} />
                      </SettingsRowTile>
                    }
                    title={connector.name}
                    description={connectorCaption(connector)}
                    openLabel={
                      github
                        ? "Open GitHub in Source Control"
                        : `${action} ${connector.name}`
                    }
                    openText={action}
                    onOpen={(button) => {
                      if (github) {
                        onOpenSourceControl();
                      } else if (saved) {
                        directoryOpener.current = button;
                        setDetailId(connector.id);
                      } else {
                        openDialog(connector, "connect", button);
                      }
                    }}
                  />
                );
              })}
            </SettingsList>
          )}
        </SettingsSection>
      </SettingsPage>
      {detail && (
        <ConnectorDetails
          connector={detail}
          onBack={() => {
            setDetailId(null);
            requestAnimationFrame(() => directoryOpener.current?.focus());
          }}
          onReconnect={(button) => openDialog(detail, "connect", button)}
          onDisconnect={(button) => openDialog(detail, "disconnect", button)}
        />
      )}
      {dialog && (
        <ConnectorDialog
          action={dialog.action}
          connector={dialog.connector}
          open={dialog.open}
          returnFocus={dialogOpener}
          onClose={closeDialog}
          onExitComplete={() => {
            setDialog(null);
            const next = detailAfterDialog.current;
            if (next) {
              detailAfterDialog.current = null;
              setDetailId(next);
            }
          }}
          onSaved={saveConnector}
        />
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
  if (connector.status === "unavailable")
    return "Can’t reach this computer’s keychain";
  return connector.account?.name ?? connector.description;
}
