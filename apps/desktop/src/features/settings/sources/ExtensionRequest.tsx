import { useEffect, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useStatusLine } from "@/components/ui/use-status-line";
import { Plug } from "@/features/settings/icons";
import { SettingsList } from "@/features/settings/layout/SettingsList";
import {
  onExtensionRequest,
  sourcesClient,
  type ExtensionConsent,
} from "@/lib/api/sources";
import { describeFailure } from "@/lib/api/describe-failure";
import { ProgramFacts } from "./custom-source";
import { recoverRegistrationChange } from "./registration-recovery";
import { nameOfId } from "./source-rows";

/** Command requests arrive even when Settings is closed. Only this window can answer. */
export function ExtensionRequest({ onAdded }: { onAdded: () => void }) {
  const [request, setRequest] = useState<ExtensionConsent | null>(null);
  const [visibleRequest, setVisibleRequest] = useState<ExtensionConsent | null>(
    null,
  );
  const statusLine = useStatusLine();
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let current = true;
    let dismiss: (() => void) | void;
    function failed(reason: unknown) {
      if (!current) return;
      const failure = describeFailure(reason, "load ticket source requests");
      dismiss = statusLine.show({
        tone: "error",
        message: failure.title,
        details: failure.details,
        action: { label: "Retry", run: () => setRetry((value) => value + 1) },
      });
    }
    const dispose = onExtensionRequest((next) => {
      if (!current) return;
      dismiss?.();
      setRequest(next);
    }, failed).catch(failed);
    return () => {
      current = false;
      dismiss?.();
      void dispose.then((stop) => stop?.());
    };
  }, [retry, statusLine]);
  if (!visibleRequest) {
    if (request) setVisibleRequest(request);
    return null;
  }
  const close = () => {
    setVisibleRequest(null);
    setRequest((current) =>
      current?.token === visibleRequest.token ? null : current,
    );
  };
  return (
    <ExtensionApproval
      command
      key={visibleRequest.token}
      consent={visibleRequest}
      open={request?.token === visibleRequest.token}
      onClose={close}
      onAdded={() => {
        close();
        onAdded();
      }}
    />
  );
}

export function ExtensionApproval({
  consent,
  command = false,
  open = true,
  onClose,
  onAdded,
}: {
  consent: ExtensionConsent;
  command?: boolean;
  open?: boolean;
  onClose: () => void;
  onAdded: (id: string) => void;
}) {
  const [exit, setExit] = useState<"cancelled" | { added: string } | null>(
    null,
  );
  const [adding, setAdding] = useState(false);
  const [canceling, setCanceling] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const statusLine = useStatusLine();
  const { extension, token } = consent;
  const program = [consent.executable, ...consent.args]
    .map((part) =>
      /^[a-zA-Z0-9_./:-]+$/.test(part) ? part : JSON.stringify(part),
    )
    .join(" ");
  const verb = extension.development ? "Link" : "Add";
  const busy = extension.development ? "Linking…" : "Adding…";
  const name = command
    ? extension.id.split("-").map(nameOfId).join(" ")
    : nameOfId(extension.id);

  async function cancel() {
    setCanceling(true);
    try {
      await sourcesClient.cancelExtension(token);
      setExit("cancelled");
    } catch (reason) {
      const failure = describeFailure(reason, "cancel this request");
      setFailure(`${failure.title}. Try Cancel again.`);
    } finally {
      setCanceling(false);
    }
  }

  async function approve() {
    setAdding(true);
    setFailure(null);
    try {
      const result = await sourcesClient.addExtension(token);
      setExit({ added: result.id });
    } catch (reason) {
      const error = recoverRegistrationChange(reason, "add", statusLine);
      if (error) setFailure(error);
      else setExit({ added: extension.id });
    } finally {
      setAdding(false);
    }
  }

  return (
    <DialogShell
      open={!exit && (open || adding || canceling)}
      onExitComplete={() => {
        if (exit && exit !== "cancelled") onAdded(exit.added);
        else onClose();
      }}
      onOpenChange={(open) => {
        if (!open && !adding && !canceling) void cancel();
      }}
      title={`${verb} ${name} as a ticket source?`}
      description={
        command
          ? "A command asks for this. Nothing from the folder has run yet. Once you say yes, it runs on this computer as you, with access to your files and the network."
          : "It runs on this computer as you, with access to your files and the network."
      }
      size="sm"
      initialFocus="cancel"
      primaryLabel={adding ? busy : `${verb} source`}
      primaryIcon={<Plug size={14} />}
      blockedReason={adding ? busy : canceling ? "Canceling…" : null}
      footerNote={`${verb} only programs you trust.`}
      busy={adding || canceling}
      error={failure}
      onSubmit={() => void approve()}
    >
      <SettingsList className="source-approval shrink-0">
        <ProgramFacts
          extension={{
            ...extension,
            command: program,
            origin: extension.origin ?? extension.path,
          }}
          fromLabel="From"
        >
          {extension.origin && extension.origin !== extension.path && (
            <>
              <dt>Runs in</dt>
              <dd>
                <code className="whitespace-pre-wrap font-mono">
                  {extension.path}
                </code>
              </dd>
            </>
          )}
          <dt>Saved key</dt>
          <dd>
            {consent.saved_keys.length === 0
              ? `None saved for ${name}`
              : consent.saved_keys.length === 1
                ? `Gets the one you saved for ${consent.saved_keys[0]}`
                : `Gets the keys you saved for ${consent.saved_keys.join(", ")}`}
          </dd>
          {extension.development && (
            <>
              <dt>Changes</dt>
              <dd>Later ones run without asking you</dd>
            </>
          )}
        </ProgramFacts>
      </SettingsList>
    </DialogShell>
  );
}
