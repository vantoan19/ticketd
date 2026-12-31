import { useContext, useLayoutEffect, useRef, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Button } from "@/components/ui/button";
import { ConnectorDialog } from "@/features/settings/plugins/ConnectorDialog";
import { ShareLinearSignInDialog } from "@/features/settings/plugins/ShareLinearSignInDialog";
import {
  connectorDirectoryRead,
  updateConnectorDirectory,
} from "@/features/settings/plugins/connector-reads";
import { PausePluginFolderRequests } from "@/features/settings/plugins/plugin-folder-request-pause";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ConnectorRecovery } from "@/lib/api/bindings/ConnectorRecovery";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { formatDay } from "@/lib/format";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ConnectorNamesContext } from "./connector-names";
import { ConnectorNote } from "./ConnectorNote";
import { serviceName } from "./connector-steps";

/** Who ended a sign-in, and when, if ticketd saw it end. */
function EndedSignIn({
  connector,
  service,
  consequence,
}: {
  connector: string;
  service: string;
  consequence: string;
}) {
  const { value } = useRead(connectorDirectoryRead, null);
  const endedAt = value?.find(({ id }) => id === connector)?.sign_in_ended_at;
  const company = connector === "atlassian" ? "Atlassian" : service;
  return endedAt
    ? `${company} ended this sign-in on ${formatDay(endedAt)}, so ${consequence}.`
    : `This sign-in ended, so ${consequence}.`;
}

export function ChatConnectorRecovery({
  connectorId,
  recovery,
  agent,
  attempt,
}: {
  connectorId: PluginConnector["id"];
  recovery: ConnectorRecovery;
  /** The agent that asked, such as "Codex". */
  agent: string;
  /** What it could not do: "Read comments on FP-214". */
  attempt: string;
}) {
  const wrote = useWrote();
  const openSettings = useContext(SettingsNavigation);
  const pauseFolderRequests = useContext(PausePluginFolderRequests);
  const opener = useRef<HTMLButtonElement>(null);
  const loading = useRef(false);
  const statusMessage = useRef<HTMLParagraphElement>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [dialog, setDialog] = useState<{
    connector: PluginConnector;
    open: boolean;
    action: "connect" | "share";
  } | null>(null);
  const useNewSignIn = useRef(false);
  const [connected, setConnected] = useState<PluginConnector | null>(null);
  const [stopped, setStopped] = useState<PluginConnector | null>(null);
  const [missing, setMissing] = useState(false);
  const name = serviceName(connectorId, useContext(ConnectorNamesContext));
  const ended = recovery === "sign_in_again";
  const hasDialog = dialog !== null;
  useLayoutEffect(() => {
    if (hasDialog) return pauseFolderRequests?.();
  }, [hasDialog, pauseFolderRequests]);

  useLayoutEffect(() => {
    // The status replaces the opener. Focus it after the same commit, unless
    // the person moved to another control during lookup or sign-in.
    const status = statusMessage.current;
    if (hasDialog || !status) return;
    const active = document.activeElement;
    if (
      !active ||
      active === document.body ||
      active === opener.current ||
      active.closest('[hidden], [inert], [aria-hidden="true"]')
    ) {
      status.focus();
    }
  }, [connected, hasDialog, stopped]);

  async function open(button: HTMLButtonElement) {
    if (loading.current) return;
    loading.current = true;
    opener.current = button;
    setBusy(true);
    setFailure(null);
    setMissing(false);
    try {
      const connectors = await pluginsClient.list();
      const connector = connectors.find(({ id }) => id === connectorId);
      if (connector?.plugin_changes_pending) {
        setStopped(connector);
      } else if (
        connector?.status === "connected" ||
        connector?.status === "session_only"
      ) {
        setConnected(connector);
      } else if (connector) {
        setDialog({
          connector,
          open: true,
          action:
            connector.id === "linear" && connector.linear_sources?.length
              ? "share"
              : "connect",
        });
      } else {
        setMissing(true);
      }
    } catch (reason) {
      setFailure(describeFailure(reason, `load the ${name} connection`));
    } finally {
      setBusy(false);
      loading.current = false;
    }
  }

  function close() {
    setDialog((current) => current && { ...current, open: false });
  }

  function saved(updated: PluginConnector) {
    void wrote({ fills: [updateConnectorDirectory(updated)] });
    setConnected(updated);
    close();
  }

  function finish() {
    if (useNewSignIn.current) {
      useNewSignIn.current = false;
      setDialog(
        (current) => current && { ...current, action: "connect", open: true },
      );
    } else {
      setDialog(null);
    }
  }

  return (
    <div>
      {stopped ? (
        <>
          <p
            className="chat-connector-status text-muted-foreground"
            role="status"
            tabIndex={-1}
            ref={statusMessage}
          >
            {stopped.name} is stopped. Review the plugin’s changed files in
            Settings → Plugins.
          </p>
          {openSettings && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => openSettings("plugins")}
            >
              Open Plugins in Settings
            </Button>
          )}
        </>
      ) : connected && !dialog ? (
        <p
          className="chat-connector-status text-muted-foreground"
          role="status"
          tabIndex={-1}
          ref={statusMessage}
        >
          Connected to {connected.name}. Ask your agent to continue when you’re
          ready.
        </p>
      ) : (
        <ConnectorNote
          connector={connectorId}
          title={ended ? `Sign in to ${name} again` : `${agent} needs ${name}`}
          action={(titleId) => (
            <Button
              type="button"
              variant="outline"
              size="compact"
              aria-busy={busy}
              aria-describedby={titleId}
              onClick={(event) => void open(event.currentTarget)}
            >
              <DesktopIcon
                name={ended ? "LogIn" : "Plug"}
                size={14}
                data-icon="inline-start"
              />
              {ended ? "Sign in" : "Connect"}
            </Button>
          )}
        >
          {ended ? (
            <EndedSignIn
              connector={connectorId}
              service={name}
              consequence={`${agent} couldn’t ${attempt.charAt(0).toLowerCase()}${attempt.slice(1)}`}
            />
          ) : (
            "Not connected yet. Agents read without asking, and ask before they change anything."
          )}
        </ConnectorNote>
      )}
      {missing && (
        <p
          className="chat-connector-status text-muted-foreground"
          role="status"
        >
          This connector is unavailable. Check Settings → Plugins.
        </p>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {dialog?.action === "share" && (
        <ShareLinearSignInDialog
          connector={dialog.connector}
          sources={dialog.connector.linear_sources ?? []}
          open={dialog.open}
          returnFocus={opener}
          onClose={close}
          onSaved={saved}
          onExitComplete={finish}
          onUseNewSignIn={() => {
            useNewSignIn.current = true;
            close();
          }}
        />
      )}
      {dialog?.action === "connect" && (
        <ConnectorDialog
          connector={dialog.connector}
          open={dialog.open}
          returnFocus={opener}
          onClose={close}
          onSaved={saved}
          onExitComplete={finish}
        />
      )}
    </div>
  );
}
