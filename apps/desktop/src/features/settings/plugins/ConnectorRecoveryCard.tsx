import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { useId } from "react";
import { ArrowRightToLine, Plug } from "@/lib/icons";
import { StatusDot } from "@/components/ui/status-dot";
import { Button } from "@/components/ui/button";
import type { ConnectorRecovery } from "@/lib/api/bindings/ConnectorRecovery";
import type { PluginConnector } from "@/lib/api/plugins";
import { ConnectorMark } from "./PluginsPicture";

export function ConnectorRecoveryCard({
  connector,
  recovery,
  busy,
  onConnect,
}: {
  connector: Pick<PluginConnector, "id" | "name">;
  recovery: ConnectorRecovery;
  busy?: boolean;
  onConnect: (button: HTMLButtonElement) => void;
}) {
  const ended = recovery === "sign_in_again";
  const titleId = useId();
  return (
    <Alert role="status" presentation="card" size="compact">
      <span
        className="grid size-10 shrink-0 place-items-center rounded-(--radius-card) shadow-(--shadow-border-base)"
        aria-hidden="true"
      >
        <ConnectorMark id={connector.id} />
      </span>
      <div className="min-w-0 flex-1 wrap-anywhere">
        <AlertTitle id={titleId}>
          {ended && <StatusDot tone="attention" />}
          {ended
            ? `Sign in to ${connector.name} again`
            : `Connect ${connector.name}`}
        </AlertTitle>
        <AlertDescription>
          {ended
            ? "Agents can use this connector again after you sign in."
            : "Connect to let agents read from this service in the Chat."}
        </AlertDescription>
      </div>
      <AlertActions>
        <Button
          type="button"
          variant="outline"
          size="sm"
          aria-busy={busy}
          aria-describedby={titleId}
          onClick={(event) => onConnect(event.currentTarget)}
        >
          {ended ? <ArrowRightToLine aria-hidden /> : <Plug aria-hidden />}
          {ended ? "Sign in again" : "Connect"}
        </Button>
      </AlertActions>
    </Alert>
  );
}
