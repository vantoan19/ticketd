import { useContext, useRef, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ConnectorDialog } from "@/features/settings/plugins/ConnectorDialog";
import { ConnectorRecoveryCard } from "@/features/settings/plugins/ConnectorRecoveryCard";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ConnectorRecovery } from "@/lib/api/bindings/ConnectorRecovery";
import { connectorName } from "@/lib/api/connector-call";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { ConnectorNamesContext } from "./connector-names";

export function ChatConnectorRecovery({
  connectorId,
  recovery,
}: {
  connectorId: PluginConnector["id"];
  recovery: ConnectorRecovery;
}) {
  const opener = useRef<HTMLButtonElement>(null);
  const loading = useRef(false);
  const connectedMessage = useRef<HTMLParagraphElement>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [dialog, setDialog] = useState<{
    connector: PluginConnector;
    open: boolean;
  } | null>(null);
  const [connected, setConnected] = useState<PluginConnector | null>(null);
  const [missing, setMissing] = useState(false);
  const name = connectorName(connectorId, useContext(ConnectorNamesContext));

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
      if (
        connector?.status === "connected" ||
        connector?.status === "session_only"
      ) {
        setConnected(connector);
        focusConnected();
      } else if (connector) {
        setDialog({ connector, open: true });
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

  function focusConnected() {
    requestAnimationFrame(() => connectedMessage.current?.focus());
  }

  return (
    <div className="ms-6">
      {connected && !dialog ? (
        <p
          className="text-sm text-muted-foreground"
          role="status"
          tabIndex={-1}
          ref={connectedMessage}
        >
          Connected to {connected.name}. Ask your agent to continue when you’re
          ready.
        </p>
      ) : (
        <ConnectorRecoveryCard
          connector={{ id: connectorId, name }}
          recovery={recovery}
          busy={busy}
          onConnect={(button) => void open(button)}
        />
      )}
      {missing && (
        <p className="text-sm text-muted-foreground" role="status">
          This connector is unavailable. Check Settings → Plugins.
        </p>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {dialog && (
        <ConnectorDialog
          connector={dialog.connector}
          action="connect"
          open={dialog.open}
          returnFocus={opener}
          onClose={close}
          onSaved={(updated) => {
            setConnected(updated);
            close();
          }}
          onExitComplete={() => {
            setDialog(null);
            if (connected) focusConnected();
          }}
        />
      )}
    </div>
  );
}
