import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useEffect, useRef, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { FailureCaption } from "@/components/ui/failure-alert";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { type AutomationAgent } from "@/features/automations/client";
import { agentReach, folderName } from "@/features/automations/automation-text";
import {
  harnessStanding,
  useHarnessStatus,
} from "@/features/automations/use-harnesses";
import { useChatClient } from "@/features/chats/client";
import { withoutVerbatim } from "@/lib/paths";
import type { Project } from "@/lib/api/client";

/**
 * The panel beside the canvas that sets up the selected card. It takes focus
 * when it opens, and Esc closes it; the editor returns focus to the card.
 * Delete, pressed on the panel and not in one of its fields, is `onDelete`.
 */
export function StepPanel({
  title,
  icon,
  onClose,
  onDelete,
  actions,
  children,
}: {
  title: string;
  icon: ReactNode;
  onClose: () => void;
  onDelete?: () => void;
  /** Controls of the head, before Close. */
  actions?: ReactNode;
  children: ReactNode;
}) {
  const panel = useRef<HTMLElement>(null);
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);
  return (
    <aside
      ref={panel}
      className="flow-panel"
      aria-label={title}
      tabIndex={-1}
      onKeyDown={(event) => {
        if (event.key === "Delete" && event.target === event.currentTarget)
          onDelete?.();
        // An input method's Escape only drops the word being composed.
        if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
        // A menu or dialog in the panel closes first. A tooltip also takes the
        // key, but it is not what the person is closing.
        if (
          event.defaultPrevented &&
          event.target instanceof Element &&
          event.target.closest("[role=menu],[role=dialog]")
        )
          return;
        event.stopPropagation();
        onClose();
      }}
    >
      <div className="flow-panel-head">
        <h3>
          {icon}
          <span className="truncate">{title}</span>
        </h3>
        {actions}
        <IconButton label="Close panel" onClick={onClose}>
          <DesktopIcon name="X" size="inherit" />
        </IconButton>
      </div>
      {children}
    </aside>
  );
}

export function RunAgentFields({
  agentId,
  folder,
  agents,
  projects,
  onChange,
  onNewAgent,
  onEditAgent,
  onFail,
}: {
  agentId: string | null;
  folder: string | null;
  agents: AutomationAgent[];
  /** Their folders are offered as the step's folder. */
  projects: Project[];
  onChange: (patch: { agent_id?: string; execution_folder?: string }) => void;
  onNewAgent: (opener: HTMLButtonElement | null) => void;
  onEditAgent: (id: string) => void;
  onFail: (reason: unknown) => void;
}) {
  const chat = useChatClient();
  const agentPicker = useRef<HTMLButtonElement>(null);
  const agent = agents.find((item) => item.id === agentId);
  const agentName = agent ? agent.name.trim() || "New agent" : null;
  const statusOf = useHarnessStatus();
  const catalog = useHarnessCatalog();
  const info = (harness: string) =>
    catalog.find((entry) => entry.id === harness);
  // A hint only: the Automation may sync to a desktop that has the harness,
  // and a run that cannot start here says why.
  const harnessMissing =
    agent && !harnessStanding(statusOf(agent.harness)).usable
      ? `${info(agent.harness)?.name ?? agent.harness} ${
          statusOf(agent.harness) === "not_installed"
            ? "is not installed on"
            : "cannot run on"
        } this computer, so this step cannot run here.`
      : null;
  return (
    <>
      <div className="flow-panel-section">
        <span aria-hidden="true">Agent</span>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              ref={agentPicker}
              variant="outline"
              className="w-full justify-start"
              aria-label={agentName ? `Agent: ${agentName}` : "Agent"}
              data-unset={agentName ? undefined : ""}
            >
              <DesktopIcon name="Bot" size="inherit" />
              <span className="flow-pick-text">
                {agentName ?? "Choose an agent"}
              </span>
              <DesktopIcon name="ChevronDown" size="inherit" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="start"
            className="w-70"
            aria-label="Agent"
          >
            <DropdownMenuRadioGroup
              value={agentId ?? ""}
              onValueChange={(id) => onChange({ agent_id: id })}
            >
              {agents.map((item) => (
                <DropdownMenuRadioItem
                  key={item.id}
                  value={item.id}
                  className="items-start whitespace-normal"
                >
                  <DesktopIcon name="Bot" size="inherit" className="mt-0.5" />
                  <span className="flow-menu-item-text">
                    {item.name.trim() || "New agent"}
                    <small>{info(item.harness)?.name ?? item.harness}</small>
                  </span>
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
            {agents.length > 0 && <DropdownMenuSeparator />}
            <DropdownMenuItem onSelect={() => onNewAgent(agentPicker.current)}>
              <DesktopIcon name="Plus" size="inherit" />
              New agent…
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        {agent && (
          <p className="flow-panel-note">
            {agentReach(agent, info(agent.harness))}{" "}
            <button
              type="button"
              className="settings-link"
              onClick={() => onEditAgent(agent.id)}
            >
              Edit agent
            </button>
          </p>
        )}
        {harnessMissing && <p className="flow-panel-note">{harnessMissing}</p>}
        {agent && statusOf.failure && (
          <FailureCaption
            label={
              statusOf.kept && statusOf(agent.harness) !== "unknown"
                ? "Couldn't check again"
                : "Couldn't check"
            }
            failure={statusOf.failure}
            onRetry={() => void statusOf.retry()}
          />
        )}
      </div>
      <div className="flow-panel-section">
        <span aria-hidden="true">Folder</span>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              variant="outline"
              className="w-full justify-start"
              aria-label={folder ? `Folder: ${folder}` : "Folder"}
            >
              <DesktopIcon name="Folder" size="inherit" />
              <span className="flow-pick-text">
                {folder ? folderName(folder) : "Choose a folder"}
              </span>
              <DesktopIcon name="ChevronDown" size="inherit" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="start"
            className="w-70"
            aria-label="Folder"
          >
            {/* The projects' folders first: most agents work in one. */}
            {projects.flatMap((project) =>
              // As a person writes the path: without the verbatim prefix.
              project.paths.map(withoutVerbatim).map((path) => (
                <DropdownMenuItem
                  key={`${project.id} ${path}`}
                  className="items-start whitespace-normal"
                  onSelect={() => onChange({ execution_folder: path })}
                >
                  <DesktopIcon
                    name="Folder"
                    size="inherit"
                    className="mt-0.5"
                  />
                  <span className="flow-menu-item-text min-w-0">
                    {project.name}
                    <small className="break-all">{path}</small>
                  </span>
                </DropdownMenuItem>
              )),
            )}
            {projects.some((project) => project.paths.length > 0) && (
              <DropdownMenuSeparator />
            )}
            <DropdownMenuItem
              onSelect={() =>
                void chat
                  .pickFolder()
                  .then(
                    (path) => path && onChange({ execution_folder: path }),
                    onFail,
                  )
              }
            >
              <DesktopIcon name="FolderOpen" size="inherit" />
              Choose a folder…
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <p className="flow-panel-note">
          {folder ? <code>{folder}</code> : "The agent works in this folder."}
        </p>
      </div>
    </>
  );
}
