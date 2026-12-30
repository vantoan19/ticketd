/**
 * The Chat list's filter to one saved Agent. It narrows the same rows as the other
 * filters, so a Chat shared by several Agents keeps one row and one unread state.
 */
import { useCallback, useEffect, useMemo, useState } from "react";
import { ChevronDown } from "@/lib/icons";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useChatClient } from "@/features/chats/client";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { agentsClient, type AgentChats } from "./client";

const ALL = "all";

export function useAgentFilter(chats: readonly { id: string }[] | undefined) {
  const client = useChatClient();
  const change = useWorkspaceChange();
  const [agents, setAgents] = useState<AgentChats[]>([]);
  const [chosen, setChosen] = useState(ALL);
  /** The Chat app of the chosen Agent, when it cannot run here. */
  const [missing, setMissing] = useState<{ id: string; app: string }>();
  // A new or gone Chat may change who takes part; a streamed update cannot.
  const known = chats?.map((chat) => chat.id).join();
  const load = useCallback(
    // Without saved Agents, or when they cannot be read, the list is just the list.
    () => agentsClient.chats().then(setAgents, () => {}),
    [],
  );
  useEffect(() => {
    if (known !== undefined) void load();
  }, [known, change, load]);
  const identityByChat = useMemo(() => {
    const byChat = new Map<string, string | null>();
    for (const entry of agents) {
      for (const id of entry.chat_ids) {
        // Multiple participants share the Harness mark.
        byChat.set(id, byChat.has(id) ? null : entry.agent_id);
      }
    }
    return byChat;
  }, [agents]);
  const agent = agents.find((entry) => entry.agent_id === chosen);
  const harness = agent?.harness;
  useEffect(() => {
    if (!harness) return;
    let stale = false;
    client.harnesses().then(
      (all) => {
        if (stale) return;
        const status = all.find((entry) => entry.id === harness);
        setMissing(
          status && !status.usable
            ? { id: harness, app: status.name }
            : undefined,
        );
      },
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [client, harness]);

  const control = agents.length > 0 && (
    <>
      <DropdownMenu onOpenChange={(open) => open && void load()}>
        <DropdownMenuTrigger asChild>
          <Button type="button" variant="ghost" size="control">
            <span className="truncate">Agent: {agent?.name ?? "All"}</span>
            <ChevronDown aria-hidden />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          <DropdownMenuRadioGroup value={chosen} onValueChange={setChosen}>
            <DropdownMenuRadioItem value={ALL}>
              All Agents
            </DropdownMenuRadioItem>
            {agents.map((entry) => (
              <DropdownMenuRadioItem
                key={entry.agent_id}
                value={entry.agent_id}
              >
                {entry.name}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
      {agent && missing?.id === agent.harness && (
        <Alert tone="attention" role="status">
          <AlertDescription>
            {`${missing.app} isn't available on this computer, so ${agent.name} can't run here.`}
          </AlertDescription>
        </Alert>
      )}
    </>
  );

  const agentChatIds = useMemo(
    () => (agent ? new Set(agent.chat_ids) : null),
    [agent],
  );
  const matches = useCallback(
    (chat: { id: string }) => !agentChatIds || agentChatIds.has(chat.id),
    [agentChatIds],
  );
  const reset = useCallback(() => setChosen(ALL), []);

  return {
    control,
    active: Boolean(agent),
    identityByChat,
    matches,
    reset,
  };
}
