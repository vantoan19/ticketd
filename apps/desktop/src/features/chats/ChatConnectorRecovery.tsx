import { useRef, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ConnectorDialog } from "@/features/settings/plugins/ConnectorDialog";
import { ConnectorRecoveryCard } from "@/features/settings/plugins/ConnectorRecoveryCard";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ConnectorRecovery } from "@/lib/api/bindings/ConnectorRecovery";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";

const linear = { id: "linear", name: "Linear" } as const;

export function ChatConnectorRecovery({
  recovery,
}: {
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
  const [connected, setConnected] = useState(false);

  async function open(button: HTMLButtonElement) {
    if (loading.current) return;
    loading.current = true;
    opener.current = button;
    setBusy(true);
    setFailure(null);
    try {
      const connectors = await pluginsClient.list();
      const connector = connectors.find(({ id }) => id === linear.id);
      if (
        connector?.status === "connected" ||
        connector?.status === "session_only"
      ) {
        showConnected();
      } else if (connector) {
        setDialog({ connector, open: true });
      }
    } catch (reason) {
      setFailure(describeFailure(reason, "load the Linear connection"));
    } finally {
      setBusy(false);
      loading.current = false;
    }
  }

  function close() {
    setDialog((current) => current && { ...current, open: false });
  }

  function showConnected() {
    setConnected(true);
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
          Connected to Linear. Ask your agent to continue when you’re ready.
        </p>
      ) : (
        <ConnectorRecoveryCard
          connector={linear}
          recovery={recovery}
          busy={busy}
          onConnect={(button) => void open(button)}
        />
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {dialog && (
        <ConnectorDialog
          connector={dialog.connector}
          action="connect"
          open={dialog.open}
          returnFocus={opener}
          onClose={close}
          onSaved={() => {
            setConnected(true);
            close();
          }}
          onExitComplete={() => {
            setDialog(null);
            if (connected) showConnected();
          }}
        />
      )}
    </div>
  );
}
