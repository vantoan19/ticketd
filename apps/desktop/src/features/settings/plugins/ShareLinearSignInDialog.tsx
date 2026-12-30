import { useId, useRef, useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  pluginsClient,
  type LinearSourceChoice,
  type PluginConnector,
} from "@/lib/api/plugins";
import { Disclosure, RetainedToolChoices } from "./ConnectorDialog";
import { ConnectorConnectionMarks } from "./PluginsPicture";

export function ShareLinearSignInDialog({
  connector,
  sources,
  open,
  returnFocus,
  onClose,
  onExitComplete,
  onSaved,
  onUseNewSignIn,
}: {
  connector: PluginConnector;
  sources: LinearSourceChoice[];
  open: boolean;
  returnFocus: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onExitComplete: () => void;
  onSaved: (connector: PluginConnector) => void;
  onUseNewSignIn?: () => void;
}) {
  const label = useId();
  const inFlight = useRef(false);
  const [id, setId] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const reconnecting = connector.status === "sign_in_again";
  const selected =
    sources.length === 1
      ? sources[0]
      : sources.find((source) => source.id === id);

  async function share() {
    if (inFlight.current || !selected) return;
    inFlight.current = true;
    setBusy(true);
    setFailure(null);
    try {
      onSaved(await pluginsClient.shareLinearSourceSignIn(selected));
    } catch (reason) {
      setFailure(
        describeFailure(reason, "share the Linear ticket source sign-in"),
      );
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next && !inFlight.current) onClose();
      }}
      onExitComplete={onExitComplete}
      returnFocus={returnFocus}
      title="Let agents use Linear"
      description={
        selected
          ? `Agents will use your sign-in for tickets, ${selected.account}.`
          : "Choose which ticket source sign-in agents can use."
      }
      size="sm"
      primaryLabel="Let agents use it"
      blockedReason={selected ? null : "Choose a Linear ticket source first."}
      onSubmit={() => void share()}
      footerLeading={
        onUseNewSignIn && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={busy}
            onClick={onUseNewSignIn}
          >
            Use a new sign-in
          </Button>
        )
      }
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
    >
      {sources.length > 1 && (
        <div className="mb-3 flex flex-col gap-2">
          <span className="text-sm font-medium" id={label}>
            Ticket source
          </span>
          <Select
            value={id}
            disabled={busy}
            onValueChange={(next) => {
              setId(next);
              setFailure(null);
            }}
          >
            <SelectTrigger size="sm" aria-labelledby={label}>
              <SelectValue placeholder="Choose a ticket source" />
            </SelectTrigger>
            <SelectContent>
              {sources.map((source) => (
                <SelectItem key={source.id} value={source.id}>
                  {source.name} · {source.account}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      )}
      <div className="pic-hero plugins-share-picture">
        <ConnectorConnectionMarks connectorId={connector.id} state="off" />
      </div>
      <ul
        className="plugins-consent"
        aria-label="Before you connect"
        role="list"
      >
        <Disclosure icon="Shield" heading="Agents can open whatever you can">
          {connector.opens}
        </Disclosure>
        <Disclosure
          icon="Eye"
          heading={
            reconnecting
              ? "Read tools"
              : "In your Chats, agents read without asking"
          }
        >
          {connector.reads}
        </Disclosure>
        {reconnecting ? (
          <RetainedToolChoices />
        ) : (
          <Disclosure icon="CircleDot" heading="Agents ask first">
            {connector.asks}
          </Disclosure>
        )}
        <Disclosure icon="Lock" heading="The sign-in stays on this computer">
          In its keychain. It never syncs, and agents never see it.
        </Disclosure>
      </ul>
    </DialogShell>
  );
}
