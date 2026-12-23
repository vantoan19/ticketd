import { useCallback, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { changeLines, type Names } from "@/features/agents/change-lines";
import {
  proposalsClient,
  type AppliedChange,
  type Revision,
} from "@/features/agents/proposals-client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import "@/features/agents/proposals.css";

const CAUSE: Record<Revision["cause"], string> = {
  edit: "Before your edit",
  automation_editor: "Before an edit in Automations",
  proposal: "Before an accepted suggestion",
  restore: "Before a restore",
};

/**
 * Earlier settings of one Agent or Automation on this computer. It shows nothing
 * until there are some.
 */
export function ChangeHistory({
  targetId,
  names,
  onRestored,
}: {
  targetId: string;
  names: Names;
  onRestored: (applied: AppliedChange) => void;
}) {
  const [revisions, setRevisions] = useState<Revision[]>([]);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => {
    proposalsClient
      .revisions(targetId)
      .then(setRevisions, (error: unknown) =>
        setFailure(describeFailure(error, "read the history")),
      );
  }, [targetId]);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);

  const restore = (id: string) => {
    setBusy(true);
    setFailure(null);
    proposalsClient.restore(id).then(
      (applied) => {
        setBusy(false);
        load();
        onRestored(applied);
      },
      (error: unknown) => {
        setBusy(false);
        setFailure(describeFailure(error, "restore that version"));
      },
    );
  };

  if (revisions.length === 0 && !failure) return null;
  return (
    <section className="change-history" aria-label="History">
      <h3>History</h3>
      {failure && <FailureAlert size="compact" failure={failure} />}
      <ul>
        {revisions.map((revision) => {
          const when = new Date(revision.replaced_at).toLocaleString();
          return (
            <li key={revision.id}>
              <details>
                <summary>
                  {CAUSE[revision.cause]} · {when}
                </summary>
                <dl>
                  {changeLines(revision.configuration, names).map(
                    ({ label, text }) => (
                      <div key={label}>
                        <dt>{label}</dt>
                        <dd>
                          <pre>{text || "Empty"}</pre>
                        </dd>
                      </div>
                    ),
                  )}
                </dl>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={busy}
                  onClick={() => restore(revision.id)}
                >
                  Restore
                </Button>
              </details>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
