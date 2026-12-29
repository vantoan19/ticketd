import { useEffect, useState } from "react";
import { agentsClient } from "@/features/agents/client";
import { useChatClient } from "@/features/chats/client";
import type { TodayRecipient } from "@/lib/api/today";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";

export type GiveChoice = {
  to: TodayRecipient;
  name: string;
  handle?: string;
  harness: string;
  description?: string;
  avatar?: string;
  busy: boolean;
};

export function useTodayRecipients(active: boolean) {
  const chat = useChatClient();
  const attention = useInboxAttention();
  const [options, setOptions] = useState<{
    choices: GiveChoice[];
    savedChats: Awaited<ReturnType<typeof agentsClient.chats>>;
  }>();
  useEffect(() => {
    if (!active) return;
    let stale = false;
    void Promise.all([
      agentsClient.list().catch(() => []),
      agentsClient.chats().catch(() => []),
      chat.harnesses(false, true).catch(() => []),
    ]).then(([agents, savedChats, apps]) => {
      if (stale) return;
      setOptions({
        choices: [
          ...agents.map((agent): GiveChoice => ({
            to: { kind: "agent", id: agent.id },
            name: agent.name,
            ...(agent.handle_ambiguous ? {} : { handle: agent.handle }),
            harness: agent.runs_with.harness,
            description: agent.description,
            avatar: agent.avatar,
            busy: false,
          })),
          ...apps.map((app): GiveChoice => ({
            to: { kind: "app", id: app.id },
            name: app.name,
            harness: app.id,
            busy: false,
          })),
        ],
        savedChats,
      });
    });
    return () => {
      stale = true;
    };
  }, [active, chat]);
  if (!options) return;
  const working = (attention?.chats ?? []).filter(
    ({ activity }) => activity === "working" || activity === "waiting",
  );
  return options.choices.map((choice) => ({
    ...choice,
    busy:
      choice.to.kind === "app"
        ? working.some(({ harness_id }) => harness_id === choice.to.id)
        : options.savedChats.some(
            ({ agent_id, chat_ids }) =>
              agent_id === choice.to.id &&
              working.some(({ id }) => chat_ids.includes(id)),
          ),
  }));
}
