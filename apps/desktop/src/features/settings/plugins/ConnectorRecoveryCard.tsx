import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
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
  return (
    <Alert role="status" presentation="card">
      <AlertTitle>
        <ConnectorMark id={connector.id} />
        {ended ? "Sign-in ended" : `Connect ${connector.name}`}
      </AlertTitle>
      <AlertDescription>
        {ended
          ? `Agents can use ${connector.name} again after you sign in.`
          : `Connect ${connector.name} to let agents read from it in this Chat.`}
      </AlertDescription>
      <AlertActions>
        <Button
          type="button"
          variant="outline"
          size="sm"
          aria-busy={busy}
          onClick={(event) => onConnect(event.currentTarget)}
        >
          {ended ? "Sign in again" : "Connect"}
        </Button>
      </AlertActions>
    </Alert>
  );
}
