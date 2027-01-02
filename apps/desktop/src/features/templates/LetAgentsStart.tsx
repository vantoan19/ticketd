import { useRef, useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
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
import {
  templatesClient,
  useAgentsQuestions,
  type AgentsQuestion,
} from "./api";
import "./templates.css";

type Asked = AgentsQuestion["agents"][number];

const words = new Intl.ListFormat("en");

/** How far an Agent may go, for one of them and for several. Each goes further than the one before. */
const CAN: Record<Asked["access"], readonly [string, string]> = {
  read: ["reads", "read"],
  check: ["runs checks", "run checks"],
  edit: ["edits files and runs commands", "edit files and run commands"],
};

/** "Iris runs checks. You start Rae, who edits files and runs commands." */
function gets(agents: readonly Asked[]) {
  return [true, false]
    .flatMap((byItself) =>
      (Object.keys(CAN) as Asked["access"][]).flatMap((access) => {
        const names = agents
          .filter((one) => one.by_itself === byItself && one.access === access)
          .map(({ name }) => name);
        if (!names.length) return [];
        const does = CAN[access][names.length > 1 ? 1 : 0];
        return byItself
          ? [`${words.format(names)} ${does}.`]
          : [`You start ${words.format(names)}, who ${does}.`];
      }),
    )
    .join(" ");
}

/** How far the commands of an app reach, for those that run any. */
const REACH: Record<string, string> = {
  "claude-code": "Claude Code can run any command on this computer.",
  codex: "Codex can only write in the ticket’s folder.",
};

/**
 * Says that Agents of these Workflows still only read, and asks. Shows nothing
 * once none of them waits.
 */
export function LetAgentsStartRow({
  workflows,
  title,
  started,
}: {
  workflows: readonly string[];
  /** The heading above the row, where it stands in a section of its own. */
  title?: string;
  /** What stands there once nobody waits. */
  started?: ReactNode;
}) {
  const [asking, setAsking] = useState(false);
  const questions = useAgentsQuestions();
  const waits = questions.value?.some(({ workflow_id }) =>
    workflows.includes(workflow_id),
  );
  const list = (
    <SettingsList>
      <SettingsRow
        leading={<DesktopIcon name="Zap" />}
        title="Let the Agents start"
        description="So far they can only read, and none starts by itself."
        openText="Switch on…"
        onOpen={() => setAsking(true)}
      />
    </SettingsList>
  );
  const row = waits ? list : questions.value && started;
  return (
    <>
      {row &&
        (title ? <SettingsSection title={title}>{row}</SettingsSection> : row)}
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
  const notes = [
    ...new Set(
      theirs
        .filter(({ access }) => access !== "read")
        .flatMap(({ agent_id }) => {
          const agent = agents.find(({ id }) => id === agent_id);
          return REACH[agent?.runs_with.harness ?? ""] ?? [];
        }),
    ),
  ].join(" ");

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
                <span>{gets(flow.agents)}</span>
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
        {notes && <p className="tpl-use-note">{notes}</p>}
      </div>
    </DialogShell>
  );
}
