import { useEffect, useState } from "react";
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
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsClient } from "@/features/agents/client";
import { useChatClient } from "@/features/chats/client";
import { ticketRead, useRead } from "@/lib/workspace-reads";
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

export function TodayGiveMenu({
  reference,
  title,
  choices,
  disabled,
  onChoose,
}: {
  reference: string | null | undefined;
  title: string;
  choices: GiveChoice[] | undefined;
  disabled: boolean;
  onChoose: (choice: GiveChoice) => void;
}) {
  const [open, setOpen] = useState(false);
  const ticket = useRead(ticketRead, reference ?? "", {
    active: open && Boolean(reference),
  });
  const assigned = ticket.value?.assigned_agent;
  const preferred = choices?.find(
    ({ to }) => to.kind === "agent" && to.id === assigned?.id,
  );
  const available = choices?.filter((choice) => choice !== preferred);
  const groups = [
    { name: "Assigned Agent", items: preferred ? [preferred] : [] },
    { name: "Free now", items: available?.filter(({ busy }) => !busy) ?? [] },
    {
      name: "Busy, can take more",
      items: available?.filter(({ busy }) => busy) ?? [],
    },
  ];
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          aria-label={`Give ${title} to an agent`}
          disabled={disabled}
        >
          Give to agent <DesktopIcon name="ChevronDown" size={14} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {groups
          .filter(({ items }) => items.length > 0)
          .map(({ name, items }, index) => (
            <div key={name}>
              {index > 0 && <DropdownMenuSeparator />}
              <DropdownMenuLabel>{name}</DropdownMenuLabel>
              {items.map((choice) => (
                <DropdownMenuItem
                  key={`${choice.to.kind}:${choice.to.id}`}
                  onSelect={() => onChoose(choice)}
                >
                  {choice.avatar !== undefined ? (
                    <AgentFace
                      agent={{ id: choice.to.id, avatar: choice.avatar }}
                      size={18}
                    />
                  ) : (
                    <DesktopIcon name="Bot" />
                  )}
                  {choice.name}
                </DropdownMenuItem>
              ))}
            </div>
          ))}
        {assigned && !preferred && (
          <DropdownMenuItem disabled inset>
            {assigned.name} is unavailable
          </DropdownMenuItem>
        )}
        {!choices?.length && (
          <DropdownMenuItem disabled inset>
            {choices ? "No Chat apps are available" : "Reading agents…"}
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function mentionOnToday(
  draft: string,
  choices: GiveChoice[] | undefined,
) {
  if (draft.includes("\n")) return null;
  const match = /(?:^|\s)@([^@\r\n]*)$/.exec(draft);
  if (!match) return null;
  const query = match[1]!.trim().toLocaleLowerCase();
  const words = draft.slice(0, match.index).trimEnd();
  const matches =
    choices?.filter(
      ({ name, handle }) =>
        name.toLocaleLowerCase().includes(query) ||
        handle?.toLocaleLowerCase().replace(/^@/, "").includes(query),
    ) ?? [];
  const exact = matches.filter(
    ({ name, handle }) =>
      query === name.toLocaleLowerCase() ||
      query === handle?.toLocaleLowerCase().replace(/^@/, ""),
  );
  return { words, matches, exact: exact.length === 1 ? exact[0] : undefined };
}
