import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { Step, Steps } from "@/components/ui/steps";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { workspaceClient } from "@/lib/api/workspace";
import { ConnectorMark } from "./PluginsPicture";

const LINEAR_KEY_SETTINGS = "https://linear.app/settings/account/security";

type ConnectorAction = "connect" | "disconnect";

const keychainCopy =
  "The key stays in this computer’s keychain. On Linux without a keychain, it lasts until ticketd closes. The key never syncs and agents never see it.";

export function ConnectorDialog({
  action,
  connector,
  open,
  returnFocus,
  onClose,
  onExitComplete,
  onSaved,
}: {
  action: ConnectorAction;
  connector: PluginConnector;
  open: boolean;
  returnFocus: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onExitComplete: () => void;
  onSaved: (updated: PluginConnector) => void;
}) {
  const keyId = useId();
  const failureId = useId();
  const keyInput = useRef<HTMLInputElement>(null);
  const consent = useRef<HTMLUListElement>(null);
  const inFlight = useRef(false);
  const [hasKey, setHasKey] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const connecting = action === "connect";
  const reconnecting = connector.status === "sign_in_again";
  const connectLabel = reconnecting ? "Sign in again" : "Connect";

  useLayoutEffect(() => {
    if (!failure || !keyInput.current) return;
    keyInput.current.focus({ preventScroll: true });
    keyInput.current.scrollIntoView?.({ block: "nearest" });
  }, [failure]);

  async function submit() {
    if (inFlight.current) return;
    const key = keyInput.current?.value.trim() ?? "";
    if (connecting && !key) return;

    inFlight.current = true;
    setBusy(true);
    setFailure(null);
    if (keyInput.current) keyInput.current.value = "";
    setHasKey(false);
    try {
      const updated = connecting
        ? await pluginsClient.connect(connector.id, key)
        : await pluginsClient.disconnect(connector.id);
      onSaved(updated);
    } catch (reason) {
      const described = describeFailure(reason, `${action} ${connector.name}`);
      setFailure({
        ...described,
        title:
          described.code === "sign_in_refused"
            ? `${connector.name} refused this key`
            : described.title,
        details: key
          ? described.details.replaceAll(key, "[redacted]")
          : described.details,
      });
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      onExitComplete={onExitComplete}
      returnFocus={returnFocus}
      title={
        connecting
          ? `${connectLabel} ${reconnecting ? "to " : ""}${connector.name}`
          : `Disconnect ${connector.name}?`
      }
      description={
        connecting
          ? undefined
          : connector.status === "unavailable"
            ? "This disconnects the service now. ticketd removes the saved key when this computer’s keychain is available."
            : "This removes the connector’s sign-in from this computer. The API key stays active at the service."
      }
      size="sm"
      primaryLabel={
        busy
          ? connecting
            ? "Checking key…"
            : "Disconnecting…"
          : connecting
            ? connectLabel
            : "Disconnect"
      }
      primaryVariant={connecting ? "default" : "destructive"}
      blockedReason={
        connecting && !hasKey ? "Paste an API key to connect." : null
      }
      onSubmit={() => void submit()}
      busy={busy}
      initialFocus={connecting ? consent : "cancel"}
      error={
        failure && (
          <div id={failureId}>
            <FailureAlert size="compact" failure={failure} />
          </div>
        )
      }
    >
      {connecting && (
        <>
          <div className="plugins-consent-mark">
            <ConnectorMark id={connector.id} />
          </div>
          <ul
            ref={consent}
            className="plugins-consent"
            aria-label="Before you connect"
            role="list"
            tabIndex={-1}
          >
            <Disclosure icon="Shield" heading="What your key opens">
              {connector.opens}
            </Disclosure>
            <Disclosure icon="Eye" heading="Agents can read">
              {connector.reads}
            </Disclosure>
            <Disclosure icon="CircleDot" heading="Agents ask first">
              {connector.asks}
            </Disclosure>
            <Disclosure icon="Lock" heading="Where the key stays">
              {keychainCopy}
            </Disclosure>
          </ul>
          <Steps variant="settings" label={`Connect ${connector.name}`}>
            <Step
              title={`Create an API key in ${connector.name}`}
              description="Give it Read and Write access for the teams you pick."
              action={
                <Button
                  type="button"
                  variant="link"
                  size="inline"
                  onClick={() => {
                    void workspaceClient
                      .openLink(LINEAR_KEY_SETTINGS)
                      .catch((reason: unknown) =>
                        setFailure(
                          describeFailure(reason, "open Linear settings"),
                        ),
                      );
                  }}
                >
                  Open Linear <DesktopIcon name="ExternalLink" size={14} />
                </Button>
              }
            />
            <Step title={<label htmlFor={keyId}>Paste the key here</label>}>
              <Input
                ref={keyInput}
                id={keyId}
                type="password"
                autoComplete="off"
                spellCheck={false}
                aria-describedby={failure ? failureId : undefined}
                aria-invalid={
                  failure?.code === "sign_in_refused" ||
                  failure?.code === "invalid_key" ||
                  undefined
                }
                readOnly={busy}
                onChange={(event) => {
                  setHasKey(Boolean(event.currentTarget.value.trim()));
                  setFailure(null);
                }}
              />
            </Step>
          </Steps>
        </>
      )}
    </DialogShell>
  );
}

function Disclosure({
  icon,
  heading,
  children,
}: {
  icon: "Shield" | "Eye" | "CircleDot" | "Lock";
  heading: string;
  children: string;
}) {
  return (
    <li>
      <DesktopIcon name={icon} size={16} />
      <span>
        <strong className="block text-sm font-medium">{heading}</strong>
        <span className="block text-xs text-muted-foreground">{children}</span>
      </span>
    </li>
  );
}
