import { useRef, useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { accessLabel, commandReach } from "@/features/workflow/step-starts";
import { agentsRead } from "@/features/agents/reads";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { templatesClient, useAgentsQuestions } from "./api";
import "./templates.css";

const words = new Intl.ListFormat("en");

/**
 * Says that Agents of these Workflows still only read, and asks. Shows nothing
 * once none of them waits.
 */
export function LetAgentsStartRow({
  workflows,
  title,
  started,
  more,
}: {
  workflows: readonly string[];
  /** The heading above the row, where it stands in a section of its own. */
  title?: string;
  /** What stands there once nobody waits. */
  started?: ReactNode;
  /** Rows of the same list that stand there whether or not anyone waits. */
  more?: ReactNode;
}) {
  const [asking, setAsking] = useState(false);
  const questions = useAgentsQuestions();
  const waits = questions.value?.some(({ workflow_id }) =>
    workflows.includes(workflow_id),
  );
  const first = waits ? (
    <SettingsRow
      leading={<DesktopIcon name="Zap" />}
      title="Let the Agents start"
      description="So far they can only read, and none starts by itself."
      openText="Switch on…"
      onOpen={() => setAsking(true)}
    />
  ) : (
    questions.value && started
  );
  // Rows that are always there wait for the answer, so none moves down.
  const known = questions.value !== undefined || Boolean(questions.failure);
  const rows = more
    ? known && (
        <>
          {first}
          {more}
        </>
      )
    : first;
  const list = rows && <SettingsList>{rows}</SettingsList>;
  return (
    <>
      {list &&
        (title ? (
          <SettingsSection title={title}>{list}</SettingsSection>
        ) : (
          list
        ))}
      {asking && (
        <LetAgentsStart
          workflows={workflows}
          onClose={() => setAsking(false)}
        />
      )}
    </>
  );
}

/**
 * One yes for each workflow. It names who gets what and gives exactly that, so
 * nobody has to open every step. `workflows` limits the question to these IDs:
 * the ones a template just added, or the one whose page is open.
 */
export function LetAgentsStart({
  workflows,
  onClose,
}: {
  workflows?: readonly string[];
  onClose: () => void;
}) {
  const questions = useAgentsQuestions();
  const agents = useRead(agentsRead, null).value ?? [];
  const wrote = useWrote();
  const line = useStatusLine();
  const [out, setOut] = useState<readonly string[]>([]);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const request = useRef<{ id: string; key: string } | null>(null);

  const flows = (questions.value ?? []).filter(
    ({ workflow_id }) => !workflows || workflows.includes(workflow_id),
  );
  const chosen = flows.filter(({ workflow_id }) => !out.includes(workflow_id));
  const theirs = chosen.flatMap((flow) => flow.agents);
  const catalog = useHarnessCatalog();
  const reaches = [
    ...new Set(
      theirs.flatMap(({ agent_id, access }) => {
        const agent = agents.find(({ id }) => id === agent_id);
        const app = catalog.find(({ id }) => id === agent?.runs_with.harness);
        return commandReach(app, access) ?? [];
      }),
    ),
  ];

  async function allow() {
    if (busy || !chosen.length) return;
    setBusy(true);
    setFailure(null);
    // A retry after an uncertain bridge failure replays the same request.
    const key = JSON.stringify(chosen);
    if (request.current?.key !== key)
      request.current = { id: crypto.randomUUID(), key };
    try {
      const allowed = await templatesClient.letAgentsStart(
        request.current.id,
        chosen,
      );
      void wrote();
      line.show({
        message: `Switched on ${words.format([...new Set(theirs.map(({ name }) => name))])}`,
        undo: async () => {
          await templatesClient.undoLetAgentsStart(
            crypto.randomUUID(),
            allowed.id,
          );
          void wrote();
        },
      });
      onClose();
    } catch (reason) {
      setFailure(describeFailure(reason, "let the Agents start"));
      // A refusal can mean the question changed: read it again and show it.
      request.current = null;
      void wrote();
    } finally {
      setBusy(false);
    }
  }

  const single = flows.length === 1 ? flows[0] : undefined;

  return (
    <DialogShell
      open
      size="sm"
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={
        single
          ? `Let the Agents of ${single.workflow} start?`
          : "Let the Agents start?"
      }
      description="On this computer, when a ticket arrives at their step. Tickets already there stay as they are."
      primaryLabel="Let them start"
      blockedReason={
        !questions.value
          ? "Reading who waits."
          : !flows.length
            ? "Nobody waits for you here."
            : chosen.length
              ? null
              : "Choose a workflow."
      }
      busy={busy}
      preventDismiss={busy}
      onSubmit={() => void allow()}
      error={failure && <FailureAlert failure={failure} />}
    >
      <div className="tpl">
        {/* Above the list, so nobody answers without having passed it. */}
        {reaches.length > 0 && (
          <p className="mb-3 text-muted-foreground">{reaches.join(" ")}</p>
        )}
        <ul className="tpl-allow" aria-label="Who gets what">
          {flows.map((flow) => (
            <li key={flow.workflow_id}>
              {!single && (
                <input
                  type="checkbox"
                  aria-label={flow.workflow}
                  checked={chosen.includes(flow)}
                  disabled={busy}
                  onChange={(event) =>
                    setOut(
                      event.target.checked
                        ? out.filter((id) => id !== flow.workflow_id)
                        : [...out, flow.workflow_id],
                    )
                  }
                />
              )}
              <span>
                {!single && <strong>{flow.workflow}</strong>}
                {flow.agents.map(({ agent_id, name, access, by_itself }) => (
                  <span key={`${agent_id}:${by_itself}`} className="block">
                    {name}
                    {!by_itself && ", when you start it"}{" "}
                    <span className="text-muted-foreground">
                      · {accessLabel(access)}
                    </span>
                  </span>
                ))}
              </span>
              <span aria-hidden="true">
                {[...new Set(flow.agents.map(({ agent_id }) => agent_id))].map(
                  (id) => {
                    const agent = agents.find((one) => one.id === id);
                    return agent ? (
                      <AgentFace key={id} agent={agent} size={20} />
                    ) : null;
                  },
                )}
              </span>
            </li>
          ))}
        </ul>
      </div>
    </DialogShell>
  );
}
