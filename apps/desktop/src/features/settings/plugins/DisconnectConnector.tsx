import { useState } from "react";
import {
  ConfirmPopover,
  type ConfirmPopoverTarget,
} from "@/components/ui/confirm-popover";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";

/** Asks at the control that disconnects, on a connector's row or on its page. */
export function DisconnectConnector({
  connector,
  choicesAbove = false,
  bringsTickets,
  onDisconnected,
  open,
  onOpenChange,
  ...target
}: {
  connector: PluginConnector;
  /** The page lists the choices above the control. */
  choicesAbove?: boolean;
  /** The service is also a ticket source, with a sign-in of its own. */
  bringsTickets: boolean;
  onDisconnected: (updated: PluginConnector) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
} & ConfirmPopoverTarget) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  async function disconnect() {
    setBusy(true);
    setFailure(null);
    try {
      const updated = await pluginsClient.disconnect(connector.id);
      onOpenChange(false);
      onDisconnected(updated);
    } catch (reason) {
      setFailure(describeFailure(reason, `disconnect ${connector.name}`));
    } finally {
      setBusy(false);
    }
  }

  const keychainAway =
    connector.status === "unavailable" ||
    connector.status === "keychain_locked";
  return (
    <ConfirmPopover
      {...target}
      open={open}
      onOpenChange={(open) => {
        setFailure(null);
        onOpenChange(open);
      }}
      title={`Disconnect ${connector.name}?`}
      description={[
        `Agents can’t use it anymore, and your choices ${choicesAbove ? "above " : ""}are forgotten.`,
        bringsTickets && `Tickets from ${connector.name} keep coming in.`,
        keychainAway &&
          "ticketd removes the saved sign-in when this computer’s keychain is available.",
      ]
        .filter(Boolean)
        .join(" ")}
      icon={<DesktopIcon name="Unplug" />}
      confirmLabel="Disconnect"
      confirmVariant="destructive"
      busy={busy}
      error={failure}
      onConfirm={() => void disconnect()}
    />
  );
}
