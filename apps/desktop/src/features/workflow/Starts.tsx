/** What starts when a ticket gets to a status: its chips, its menu and its rows in the panel. */
import { use, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { Tooltip } from "@/components/ui/tooltip";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentAutomationsRead, agentsRead } from "@/features/agents/reads";
import {
  automationsClient,
  type Automation,
  type AutomationStep,
  type AutomationTrigger,
} from "@/features/automations/client";
import { AutomationNavigation } from "@/features/automations/navigation";
import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure } from "@/lib/api/describe-failure";
import { useRead } from "@/lib/workspace-reads/use-read";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { agentsStarted, type Place } from "./starts-at";
import "./workflow.css";

type Agent = { id: string; name: string; avatar: string };
export type Does =
  | { kind: "run_agent"; agent: Agent }
  | { kind: "notify" }
  | { kind: "change_ticket" };

export function useStarts() {
  return {
    automations: useRead(agentAutomationsRead).value ?? [],
    agents: useRead(agentsRead).value ?? [],
  };
}

const WORDS = {
  run_agent: { icon: "Bot", label: "Run agent" },
  notify: { icon: "Bell", label: "Notify me" },
  change_ticket: { icon: "SquarePen", label: "Change ticket" },
} as const;

/** An Automation as a face or an icon and a few words. */
function said(automation: Automation, agents: readonly Agent[]) {
  const [id] = agentsStarted(automation);
  const agent = agents.find((item) => item.id === id);
  if (agent)
    return {
      face: <AgentFace agent={agent} size={18} />,
      words: (
        <>
          <span className="wf-verb">Run </span>
          {agent.name}
        </>
      ),
    };
  const first = automation.steps[0]?.kind;
  const known = first && first !== "if" ? WORDS[first] : null;
  return {
    face: <DesktopIcon name={known?.icon ?? "Workflow"} size={14} />,
    words: <>{known?.label ?? (automation.name || "New Automation")}</>,
  };
}

/** Makes one, off, with its trigger filled in; and switches them on and off. */
export function useStartActions(place: { projectId: string }) {
  const line = useStatusLine();
  const wrote = useWrote();
  const fail = (reason: unknown) =>
    line.show({
      tone: "error",
      message: toFailure(reason).message,
      details: describeFailure(reason, "change the Automation").details,
    });

  async function add(at: Place, does: Does) {
    const trigger: AutomationTrigger = {
      kind: "status_changed",
      to: at.kind,
      from: null,
      ...(at.id && { to_project_status: at.id }),
    };
    const id = crypto.randomUUID();
    const step: AutomationStep =
      does.kind === "run_agent"
        ? {
            id,
            kind: does.kind,
            agent_id: does.agent.id,
            execution_folder: null,
          }
        : does.kind === "notify"
          ? {
              id,
              kind: does.kind,
              text: "{{ticket.reference}} {{ticket.title}}",
              opens: "ticket",
            }
          : { id, kind: does.kind, change: null };
    try {
      const made = await automationsClient.createAutomation();
      try {
        await automationsClient.updateAutomation(
          made.id,
          {
            name:
              does.kind === "run_agent"
                ? `Run ${does.agent.name}`
                : WORDS[does.kind].label,
            trigger,
            // A status ID belongs to one Project; a kind alone needs naming it.
            conditions: at.id
              ? []
              : [{ kind: "project", any_of: [place.projectId] }],
            steps: [step],
          },
          false,
        );
      } catch (reason) {
        await automationsClient.deleteAutomation(made.id);
        throw reason;
      }
    } catch (reason) {
      fail(reason);
    }
    await wrote();
  }

  async function setOn(automation: Automation, on: boolean) {
    try {
      await automationsClient.setAutomationEnabled(automation.id, on);
    } catch (reason) {
      fail(reason);
    }
    await wrote();
  }

  return { add, setOn };
}

function StartMenu({
  name,
  agents,
  onAdd,
  children,
}: {
  name: string;
  agents: readonly Agent[];
  onAdd: (does: Does) => void;
  children: ReactNode;
}) {
  const title = `When a ticket gets to ${name}`;
  return (
    <DropdownMenu>
      {children}
      <DropdownMenuContent
        className="w-70"
        aria-label={title}
        aria-labelledby={undefined}
      >
        <DropdownMenuLabel>{title}</DropdownMenuLabel>
        {agents.map((agent) => (
          <DropdownMenuItem
            key={agent.id}
            onSelect={() => onAdd({ kind: "run_agent", agent })}
          >
            <AgentFace agent={agent} size={18} />
            Run {agent.name}
          </DropdownMenuItem>
        ))}
        {agents.length > 0 && <DropdownMenuSeparator />}
        {(["notify", "change_ticket"] as const).map((kind) => (
          <DropdownMenuItem key={kind} onSelect={() => onAdd({ kind })}>
            <DesktopIcon name={WORDS[kind].icon} />
            {WORDS[kind].label}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** One chip for each, on the line that leads down to the status's tickets, and ⚡. */
export function StatusStarts({
  name,
  automations,
  agents,
  onAdd,
}: {
  /** Empty while the status has no name yet: nothing can start there. */
  name: string;
  automations: readonly Automation[];
  agents: readonly Agent[];
  /** Absent where nothing can be added. */
  onAdd?: ((does: Does) => void) | undefined;
}) {
  const open = use(AutomationNavigation);
  return (
    <div className="wf-here">
      {automations.map((automation) => {
        const { face, words } = said(automation, agents);
        const ready = automation.problems.length === 0;
        const state = !ready
          ? "needs setup"
          : automation.enabled
            ? "on"
            : "off";
        return (
          <Tooltip key={automation.id} content={automation.name}>
            <button
              type="button"
              className="wf-auto"
              data-off={!automation.enabled || undefined}
              aria-label={`When a ticket gets here: ${automation.name}, ${state}`}
              onClick={() => open?.(automation.id)}
            >
              {face}
              <span className="truncate">{words}</span>
              {!ready ? (
                <StatusDot tone="attention" />
              ) : (
                !automation.enabled && <span className="wf-off">Off</span>
              )}
            </button>
          </Tooltip>
        );
      })}
      <span className="wf-drop">
        {name && onAdd && (
          <StartMenu name={name} agents={agents} onAdd={onAdd}>
            <Tooltip content="When a ticket gets here…">
              <DropdownMenuTrigger asChild>
                <button
                  type="button"
                  className="wf-add"
                  aria-label={`Choose what happens when a ticket gets to ${name}`}
                >
                  <DesktopIcon name="Zap" size={13} />
                </button>
              </DropdownMenuTrigger>
            </Tooltip>
          </StartMenu>
        )}
      </span>
    </div>
  );
}

/** The panel's "When a ticket gets here". */
export function PanelStarts({
  name,
  automations,
  agents,
  onAdd,
  onSwitch,
}: {
  name: string;
  automations: readonly Automation[];
  agents: readonly Agent[];
  onAdd: (does: Does) => void;
  onSwitch: (automation: Automation, on: boolean) => void;
}) {
  const open = use(AutomationNavigation);
  return (
    <div className="flow-panel-section">
      <span>When a ticket gets here</span>
      {automations.map((automation) => {
        const { face, words } = said(automation, agents);
        const ready = automation.problems.length === 0;
        return (
          <div key={automation.id} className="wf-auto-row">
            {face}
            <button type="button" onClick={() => open?.(automation.id)}>
              <b>{words}</b>
              <small>
                {ready ? (
                  automation.name
                ) : (
                  <>
                    <StatusDot tone="attention" />
                    Finish setup
                  </>
                )}
              </small>
            </button>
            <Switch
              size="compact"
              checked={automation.enabled}
              disabled={!ready && !automation.enabled}
              aria-label={`${automation.name} on`}
              onCheckedChange={(on) => onSwitch(automation, on)}
            />
          </div>
        );
      })}
      <StartMenu name={name} agents={agents} onAdd={onAdd}>
        <DropdownMenuTrigger asChild>
          <Button variant="ghost" size="sm" className="wf-panel-add">
            <DesktopIcon name="Plus" data-icon="inline-start" />
            {automations.length ? "Add another" : "Start an Agent or a reminder"}
          </Button>
        </DropdownMenuTrigger>
      </StartMenu>
    </div>
  );
}
