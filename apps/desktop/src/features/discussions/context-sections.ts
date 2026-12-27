/** What a send would supply, read each time its list is open. */
import { useEffect, useState } from "react";
import type { ContextSection } from "@/lib/api/agent-requests";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

/** The section that says saved memory is left out. */
export const WITHHELD_MEMORY = "memory:withheld";

/** What goes whatever is unticked: a requested change, advice and advisers. */
export const alwaysSent = (section: ContextSection) =>
  section.id.endsWith(":change") ||
  section.id.endsWith(":advisers") ||
  section.id.endsWith(":source-changed") ||
  section.id.startsWith("advice:");

export function useContextSections(
  open: boolean,
  /** Who would be sent to: another recipient's context is never shown as theirs. */
  owner: string,
  load: () => Promise<ContextSection[]>,
) {
  const [loaded, setLoaded] = useState<{
    owner: string;
    sections: ContextSection[];
  } | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  useEffect(() => {
    if (!open) return;
    let stale = false;
    load().then(
      (next) => {
        if (stale) return;
        setLoaded({ owner, sections: next });
        setFailure(null);
      },
      (reason: unknown) => {
        if (!stale)
          setFailure(
            describeFailure(reason, "show the context", { readable: true }),
          );
      },
    );
    return () => {
      stale = true;
    };
  }, [open, owner, load]);

  return {
    sections: loaded?.owner === owner ? loaded.sections : [],
    failure,
  };
}
