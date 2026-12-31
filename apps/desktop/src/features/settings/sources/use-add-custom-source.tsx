import {
  useStatusLine,
  type StatusLine,
} from "@/components/ui/use-status-line";
import { ExtensionApproval } from "./ExtensionRequest";
import { useState, useEffect, useRef, type ReactNode } from "react";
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

// Settings and the CLI share one pending request. Retry its token even after
// the page or the status line goes away. Cancel is idempotent and token-scoped.
function cancelUnused(token: string, line: StatusLine) {
  let delay = 1_000;
  let timer: number | undefined;
  let dismiss: (() => void) | void;

  async function cancel(report: boolean) {
    window.clearTimeout(timer);
    timer = undefined;
    try {
      await sourcesClient.cancelExtension(token);
      dismiss?.();
    } catch (reason) {
      timer = window.setTimeout(() => void cancel(false), delay);
      delay = Math.min(delay * 2, 30_000);
      if (!report) return;
      const failure = describeFailure(
        reason,
        "cancel the ticket source request",
      );
      dismiss = line.show({
        tone: "error",
        message: failure.title,
        details: failure.details,
        action: {
          label: "Retry",
          run: () => {
            if (timer !== undefined) return cancel(true);
          },
        },
      });
    }
  }

  void cancel(true);
}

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

  const statusLine = useStatusLine();
  const mounted = useRef(false);
  const active = useRef<string | null>(null);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (active.current) cancelUnused(active.current, statusLine);
    };
  }, [statusLine]);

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
      if (!mounted.current) {
        cancelUnused(prepared.token, statusLine);
        return;
      }
      if (expectId && prepared.extension.id !== expectId) {
        cancelUnused(prepared.token, statusLine);
        setRefusal(
          `This folder is ${prepared.extension.id}, not ${expectId}. Choose the folder of ${nameOfId(expectId)}.`,
        );
        return;
      }
      active.current = prepared.token;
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
    active.current = null;
    setConsent(null);
  }

  const dialog = consent && (
    <ExtensionApproval
      consent={consent}
      onClose={close}
      onAdded={(id) => {
        close();
        onAdded(id);
      }}
    />
  );

  return {
    choose: () => void choose(),
    busy: reading || consent !== null,
    refusal,
    dialog,
  };
}
