import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import type { Agent } from "@/features/agents/client";
import { useAgentMemories } from "@/features/agents/memory";
import { agentAutomationsRead, proposalsRead } from "@/features/agents/reads";
import type { OpenAgents, ProfileTab } from "@/features/agents/route";
import { scheduleText } from "@/features/automations/automation-text";
import { useChatClient, type HarnessOptions } from "@/features/chats/client";
import { labelOf } from "@/features/chats/composer-settings";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import {
  NO_PICK,
  rememberedPick,
  startPick,
} from "@/features/chats/harness-selection";
import { plural } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads";

/** Instructions longer than this are folded behind "Show more". */
const FOLD = 320;

/**
 * What the composer calls the permissions a new Chat with this Agent starts
 * with. An Agent has no access of its own: the choice is the Chat app's, as
 * last picked on this computer. Null until the app has listed them.
 */
function usePermissionLabel({ runs_with }: Agent) {
  const client = useChatClient();
  const [options, setOptions] = useState<HarnessOptions | null>(null);
  useEffect(() => {
    let current = true;
    client.harnessOptions(runs_with.harness).then(
      (found) => current && setOptions(found),
      () => current && setOptions(null),
    );
    return () => {
      current = false;
    };
  }, [client, runs_with.harness]);
  if (options?.harness_id !== runs_with.harness) return null;
  // New Chat starts an Agent that names a model at the app's own settings.
  const { permission } = startPick(
    options,
    runs_with.model
      ? { ...NO_PICK, model: runs_with.model }
      : rememberedPick(runs_with.harness),
  );
  return permission && labelOf(options.permission, permission);
}

/** The panel beside an Agent's Overview: how it is set up and what runs it. */
export function AgentFacts({
  agent,
  state,
  onClose,
  go,
  onOpenAutomations,
}: {
  agent: Agent;
  /** `auto` shows the panel where the window has room for it. */
  state: "auto" | "open" | "closed";
  onClose: () => void;
  go: OpenAgents;
  onOpenAutomations?: (() => void) | undefined;
}) {
  const [unfolded, setUnfolded] = useState(false);
  const catalog = useHarnessCatalog();
  const { memories } = useAgentMemories(agent.id);
  const proposals = useRead(proposalsRead, null).value ?? [];
  const automations = (useRead(agentAutomationsRead, null).value ?? []).filter(
    (automation) =>
      automation.steps.some(
        (step) => step.kind === "run_agent" && step.agent_id === agent.id,
      ),
  );
  const suggested = memories.filter((m) => m.status === "suggested").length;
  const saved = memories.filter((m) => m.status === "saved").length;
  const waiting = proposals.filter(
    ({ change }) => change.kind === "agent" && change.agent_id === agent.id,
  ).length;
  const open = (tab: ProfileTab) =>
    go({ page: "profile", agentId: agent.id, tab });
  const chatApp =
    catalog.find((entry) => entry.id === agent.runs_with.harness)?.name ?? "";
  const permission = usePermissionLabel(agent);
  const settings: {
    tab: ProfileTab;
    name: string;
    icon: DesktopIconName;
    value: string;
  }[] = [
    {
      tab: "profile",
      name: "Profile",
      icon: "SlidersHorizontal",
      value: chatApp,
    },
    {
      tab: "access",
      name: "Access",
      icon: "ShieldCheck",
      value: permission || (chatApp && `${chatApp} settings`),
    },
    {
      tab: "memory",
      name: "Memory",
      icon: "BookBookmark",
      value: suggested
        ? plural(suggested, "suggestion")
        : saved
          ? `${saved} saved`
          : "",
    },
    {
      tab: "suggestions",
      name: "Suggestions",
      icon: "History",
      value: waiting ? `${waiting} new` : "",
    },
  ];
  if (state === "closed") return null;
  return (
    <aside
      className="agent-facts"
      data-state={state}
      aria-label="Agent details"
    >
      <header className="agent-bar">
        <strong>Agent details</strong>
        <div className="agent-bar-actions">
          <IconButton
            label="Hide details"
            size="icon-control"
            onClick={onClose}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </header>
      <div className="agent-scroll q-scroll">
        <section>
          <div className="agent-facts-head">
            <h3>Instructions</h3>
            <IconButton
              label="Edit instructions"
              size="icon-control"
              onClick={() => open("profile")}
            >
              <DesktopIcon name="Pencil" size={14} />
            </IconButton>
          </div>
          <p data-folded={!unfolded || undefined}>
            {agent.instructions || "No instructions yet."}
          </p>
          {agent.instructions.length > FOLD && (
            <Button
              variant="ghost-foreground"
              size="control"
              aria-expanded={unfolded}
              onClick={() => setUnfolded(!unfolded)}
            >
              {unfolded ? "Show less" : "Show more"}
            </Button>
          )}
        </section>
        <section>
          <h3>Settings</h3>
          {settings.map((row) => (
            <button
              key={row.tab}
              type="button"
              className="agent-fact"
              onClick={() => open(row.tab)}
            >
              <DesktopIcon name={row.icon} />
              <span>{row.name}</span>
              <span className="agent-fact-value">{row.value}</span>
              <DesktopIcon name="ChevronRight" size={12} />
            </button>
          ))}
        </section>
        {automations.length > 0 && (
          <section>
            <h3>Automations</h3>
            {automations.map(({ id, name, trigger }) => (
              <button
                key={id}
                type="button"
                className="agent-fact agent-fact-tall"
                disabled={!onOpenAutomations}
                onClick={onOpenAutomations}
              >
                <DesktopIcon name="Workflow" />
                <span>
                  {name}
                  <small>
                    {trigger?.kind === "schedule"
                      ? scheduleText(trigger.schedule)
                      : trigger?.kind === "by_hand"
                        ? "By hand"
                        : ""}
                  </small>
                </span>
                <DesktopIcon name="ChevronRight" size={12} />
              </button>
            ))}
          </section>
        )}
      </div>
    </aside>
  );
}
