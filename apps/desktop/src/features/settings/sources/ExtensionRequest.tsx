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
import { ProgramFacts } from "./custom-source";
import { recoverRegistrationChange } from "./registration-recovery";
import { nameOfId } from "./source-rows";

/** Command requests arrive even when Settings is closed. Only this window can answer. */
export function ExtensionRequest({ onAdded }: { onAdded: () => void }) {
  const [request, setRequest] = useState<ExtensionConsent | null>(null);
  useEffect(() => {
    let current = true;
    const dispose = onExtensionRequest((next) => {
      if (current) setRequest(next);
    });
    return () => {
      current = false;
      void dispose.then(
        (stop) => stop(),
        () => {},
      );
    };
  }, []);
  if (!request) return null;
  const close = () =>
    setRequest((current) =>
      current?.token === request.token ? null : current,
    );
  return (
    <ExtensionApproval
      command
      key={request.token}
      consent={request}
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
  onClose,
  onAdded,
}: {
  consent: ExtensionConsent;
  command?: boolean;
  onClose: () => void;
  onAdded: (id: string) => void;
}) {
  const [adding, setAdding] = useState(false);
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

  async function approve() {
    setAdding(true);
    setFailure(null);
    try {
      const result = await sourcesClient.addExtension(token);
      onAdded(result.id);
    } catch (reason) {
      const error = recoverRegistrationChange(reason, "add", statusLine);
      if (error) setFailure(error);
      else onAdded(extension.id);
    } finally {
      setAdding(false);
    }
  }

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open && !adding) {
          void sourcesClient.cancelExtension(token).catch(() => {});
          onClose();
        }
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
      blockedReason={adding ? busy : null}
      footerNote={`${verb} only programs you trust.`}
      busy={adding}
      error={failure}
      onSubmit={() => void approve()}
    >
      <SettingsList className="shrink-0">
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
                <span className="cli-code">{extension.path}</span>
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
