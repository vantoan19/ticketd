/** What starts when a ticket gets to a status: its chips, its menu and its rows in the panel. */
import { memo, use, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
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
import { AgentFace } from "@/features/agents/AgentFace";
import type { Automation } from "@/features/automations/client";
import { AutomationNavigation } from "@/features/automations/navigation";
import { WorkflowNavigation } from "./navigation";
import { agentsStarted, startsAt } from "./starts-at";
import { useStarts, WORDS, type Agent, type Does } from "./use-starts";
import type { TicketStatus } from "@/lib/statuses";
import "./workflow.css";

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
export const StatusStarts = memo(function StatusStarts({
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
});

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
  onAdd?: (does: Does) => void;
  onSwitch?: (automation: Automation, on: boolean) => void;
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
            {onSwitch && (
              <Switch
                size="compact"
                checked={automation.enabled}
                disabled={!ready && !automation.enabled}
                aria-label={`${automation.name} on`}
                onCheckedChange={(on) => onSwitch(automation, on)}
              />
            )}
          </div>
        );
      })}
      {onAdd && (
        <StartMenu name={name} agents={agents} onAdd={onAdd}>
          <span className="wf-panel-add">
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="sm">
                <DesktopIcon name="Plus" data-icon="inline-start" />
                {automations.length
                  ? "Add another"
                  : "Start an Agent or a reminder"}
              </Button>
            </DropdownMenuTrigger>
          </span>
        </StartMenu>
      )}
    </div>
  );
}

const ColumnStartsContent = memo(function ColumnStartsContent({
  projectId,
  columnId,
  columnKind,
  automations,
  agents,
}: {
  projectId: string | null;
  columnId: string;
  columnKind: TicketStatus;
  automations: readonly Automation[];
  agents: readonly Agent[];
}) {
  const open = use(WorkflowNavigation);
  const id = columnId === columnKind ? null : columnId;
  const starting = new Set(
    startsAt(automations, {
      projectId,
      id,
      kind: columnKind,
    })
      .filter(({ enabled }) => enabled)
      .flatMap(agentsStarted),
  );
  return agents
    .filter(({ id }) => starting.has(id))
    .map((agent) => (
      <span key={agent.id} className="board-column-starts">
        <IconButton
          label={`${agent.name} starts when a ticket gets here`}
          onClick={() => {
            if (projectId !== null) open?.(projectId, columnId);
            else
              open?.({
                tab: "statuses",
                statusEdit: {
                  action: "open",
                  step: { id, name: columnKind, kind: columnKind },
                },
              });
          }}
        >
          <AgentFace agent={agent} size={18} />
        </IconButton>
      </span>
    ));
});

function ColumnStartsConnected({
  projectId,
  columnId,
  columnKind,
}: {
  projectId: string | null;
  columnId: string;
  columnKind: TicketStatus;
}) {
  const { automations, agents } = useStarts();
  return (
    <ColumnStartsContent
      projectId={projectId}
      columnId={columnId}
      columnKind={columnKind}
      automations={automations}
      agents={agents}
    />
  );
}

/**
 * On a Project or No project Board: the Agents that start when a card lands in this
 * column. Each opens that step of the workflow.
 */
export const ColumnStarts = memo(
  function ColumnStarts({
    projectId,
    column,
    automations,
    agents,
  }: {
    projectId: string | null;
    /** A built-in column's id is its kind's name. */
    column: { id: string; kind: TicketStatus };
    automations?: readonly Automation[];
    agents?: readonly Agent[];
  }) {
    if (automations !== undefined && agents !== undefined) {
      return (
        <ColumnStartsContent
          projectId={projectId}
          columnId={column.id}
          columnKind={column.kind}
          automations={automations}
          agents={agents}
        />
      );
    }
    return (
      <ColumnStartsConnected
        projectId={projectId}
        columnId={column.id}
        columnKind={column.kind}
      />
    );
  },
  (before, after) =>
    before.projectId === after.projectId &&
    before.column.id === after.column.id &&
    before.column.kind === after.column.kind &&
    before.automations === after.automations &&
    before.agents === after.agents,
);
