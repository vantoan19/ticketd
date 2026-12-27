import { useState, type ReactNode } from "react";
import { Plug } from "@/features/settings/icons";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useStatusLine } from "@/components/ui/use-status-line";
import { SettingsList } from "@/features/settings/layout/SettingsList";
import { ProgramFacts } from "@/features/settings/sources/custom-source";
import { nameOfId } from "@/features/settings/sources/source-rows";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  sourcesClient,
  toSourceFailure,
  type ExtensionConsent,
} from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";

/** The refusals the core words itself, because they say what to fix in the folder. */
const REFUSALS: readonly string[] = [
  "not_a_folder",
  "no_manifest",
  "needs_newer_ticketd",
  "invalid_manifest",
];

/**
 * Picks a folder, reads it without running it, and asks once. Adding approves
 * it the way `ticketd source extension add` does. A folder that cannot be added
 * says why in `refusal` and never opens the dialog.
 */
export function useAddCustomSource({
  expectId,
  onAdded,
}: {
  /** Adding again: only this source's folder is accepted. */
  expectId?: string;
  onAdded: (id: string) => void;
}): {
  choose: () => void;
  busy: boolean;
  refusal: string | null;
  dialog: ReactNode;
} {
  const [consent, setConsent] = useState<ExtensionConsent | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [reading, setReading] = useState(false);
  const [adding, setAdding] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const statusLine = useStatusLine();

  async function choose() {
    setRefusal(null);
    setReading(true);
    try {
      const path = await workspaceClient.chooseFolder({
        title: expectId
          ? `Choose the folder of ${nameOfId(expectId)}`
          : "Choose the source’s folder",
      });
      if (path === null) return;
      const prepared = await sourcesClient.prepareExtension(path);
      if (expectId && prepared.extension.id !== expectId) {
        void sourcesClient.cancelExtension(prepared.token).catch(() => {});
        setRefusal(
          `This folder is ${prepared.extension.id}, not ${expectId}. Choose the folder of ${nameOfId(expectId)}.`,
        );
        return;
      }
      setFailure(null);
      setConsent(prepared);
    } catch (reason) {
      const problem = toSourceFailure(reason);
      setRefusal(
        REFUSALS.includes(problem.code)
          ? problem.message
          : describeFailure(problem, "read this folder").sentence,
      );
    } finally {
      setReading(false);
    }
  }

  function close() {
    if (adding) return;
    if (consent)
      void sourcesClient.cancelExtension(consent.token).catch(() => {});
    setConsent(null);
  }

  async function add(current: ExtensionConsent) {
    setAdding(true);
    setFailure(null);
    let id: string;
    try {
      id = (await sourcesClient.addExtension(current.token)).id;
    } catch (reason) {
      const failure = describeFailure(reason, "add this source");
      if (failure.code !== "extension_registration_changed") {
        setFailure(failure.sentence);
        return;
      }
      statusLine.show({ tone: "error", message: failure.sentence });
      id = current.extension.id;
    } finally {
      setAdding(false);
    }
    setConsent(null);
    onAdded(id);
  }

  const dialog = consent && (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title={`Add ${nameOfId(consent.extension.id)} as a ticket source?`}
      description="It runs on this computer as you, with access to your files and the network."
      size="sm"
      primaryLabel={adding ? "Adding…" : "Add source"}
      primaryIcon={<Plug size={14} />}
      blockedReason={adding ? "Adding…" : null}
      footerNote="Add only programs you trust."
      busy={adding}
      error={failure}
      onSubmit={() => void add(consent)}
    >
      <SettingsList>
        <ProgramFacts extension={consent.extension} fromLabel="From" />
      </SettingsList>
    </DialogShell>
  );

  return {
    choose: () => void choose(),
    busy: reading || adding,
    refusal,
    dialog,
  };
}
