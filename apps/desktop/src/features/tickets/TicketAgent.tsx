import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { TriangleAlert } from "@/lib/icons";
import { useStatusLine } from "@/components/ui/use-status-line";
import { Tooltip } from "@/components/ui/tooltip";
import { Button } from "@/components/ui/button";
import { StatusDot } from "@/components/ui/status-dot";
import { Badge } from "@/components/ui/badge";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  rankSchema,
  useChatClient,
  type ChatSummary,
} from "@/features/chats/client";
import { useLinkedChats } from "@/features/chats/chat-contexts";
import { useTicketAgents } from "@/features/chats/use-ticket-agents";
import type { BrowseTicket } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { ariaKeyShortcuts } from "@/lib/shortcuts";
import { useInboxAttention } from "./use-inbox-attention";
import { useLatestUpdateOf, type TicketState } from "./open-ticket";
import { InspectingChatId } from "./navigation";
import { progressSummary } from "./ticket-row";
import {
  AgentContext,
  RequestedTicketContext,
  requestedTicket,
} from "./ticket-agent-context";
import {
  agentState,
  isSolelyInspectingChat,
  showsTrackedWork,
  useOpenTicketAgentChat,
  useAgentActivityTime,
} from "./ticket-agent-state";

function mergeChatSummaries(projected: ChatSummary[], linked: ChatSummary[]) {
  const byId = new Map(projected.map((chat) => [chat.id, chat]));
  for (const chat of linked) {
    const previous = byId.get(chat.id);
    if (!previous) {
      byId.set(chat.id, chat);
      continue;
    }
    // Request and resolution both update the Chat's timestamp. When the reads
    // have the same timestamp, keep the higher-ranked request from either.
    const recency =
      Date.parse(chat.updated_at) - Date.parse(previous.updated_at);
    const useLinked =
      recency > 0 ||
      (!recency &&
        (chat.status.rank === "approval" || chat.status.rank === "question") &&
        rankSchema.options.indexOf(chat.status.rank) <
          rankSchema.options.indexOf(previous.status.rank));
    byId.set(chat.id, {
      ...(useLinked ? chat : previous),
      // The ticket's direct read knows where the Chat's current work belongs,
      // even when the Inbox projection has the same transcript timestamp.
      ...(chat.tracked_main_turn !== undefined && {
        tracked_main_turn: chat.tracked_main_turn,
      }),
      ...(chat.legacy_ticket_request !== undefined && {
        legacy_ticket_request: chat.legacy_ticket_request,
      }),
    });
  }
  return [...byId.values()];
}

/** Keep the opening's decision to give agents room in the document. */
export function TicketAgentSession({
  selected,
  record,
  preview,
  children,
}: {
  selected: string | null;
  record: TicketState;
  preview: BrowseTicket | undefined;
  children: (loading: boolean) => ReactNode;
}) {
  const ticket = record.value === undefined ? preview : record.value;
  const { show } = useStatusLine();
  const client = useChatClient();
  const [dismissals, setDismissals] = useState<
    { id: string; reference: string | undefined }[]
  >([]);
  const selection = useMemo(() => ({ reference: selected }), [selected]);
  const currentSelection = useRef<typeof selection | null>(null);
  const dismissUnknownAnswer = useRef<(() => void) | void>(undefined);
  useLayoutEffect(() => {
    currentSelection.current = selection;
    return () => {
      currentSelection.current = null;
      dismissUnknownAnswer.current?.();
      dismissUnknownAnswer.current = undefined;
    };
  }, [selection]);
  const reportUnknownAnswer = useCallback(() => {
    // The request card can close while its ticket is still selected.
    if (!selection.reference || currentSelection.current !== selection) return;
    dismissUnknownAnswer.current = show({
      tone: "error",
      message: "Couldn't confirm whether the answer arrived.",
    });
  }, [selection, show]);
  const { list } = useLinkedChats(
    ticket ? { kind: "ticket", id: ticket.id } : null,
  );
  const reference = ticket?.reference;
  const latest = useLatestUpdateOf(reference ?? null);
  const { failure, retry } = latest;
  useEffect(() => {
    if (!failure) return;
    show({
      tone: "error",
      message: `${failure.title}. ${failure.sentence}`,
      action: { label: "Retry", run: retry },
    });
  }, [failure, retry, show]);

  const attended = useInboxAttention()?.chats;
  const agents = useTicketAgents(ticket ? ticket.id : null);
  const linked = list?.chats;
  const chats = useMemo(
    () =>
      mergeChatSummaries(
        attended?.filter((chat) =>
          chat.tickets.some((link) => link.reference === reference),
        ) ?? [],
        linked?.filter((chat) => !chat.sub_agent) ?? [],
      ),
    [attended, linked, reference],
  );
  const now = useAgentActivityTime(chats);
  const state = useMemo(
    () =>
      agentState(
        chats,
        agents?.filter(
          (agent) => !dismissals.some(({ id }) => id === agent.work?.id),
        ) ?? [],
        now,
      ),
    [chats, agents, dismissals, now],
  );
  const dismissWork = useCallback(
    async (id: string) => {
      try {
        await client.dismissTicketWork(id);
        if (currentSelection.current !== selection) return false;
        setDismissals((previous) => [...previous, { id, reference }]);
        return true;
      } catch (error) {
        if (currentSelection.current === selection) {
          const failure = describeFailure(error, "dismiss interrupted work");
          show({
            tone: "error",
            message: `${failure.title}. ${failure.sentence}`,
          });
        }
        return false;
      }
    },
    [client, reference, selection, show],
  );
  const [opening, setOpening] = useState<{
    reference: string | undefined;
    withCard: boolean | null;
  }>({ reference, withCard: null });
  const sameOpening = opening.reference === reference;
  const placed = opening.withCard !== null;
  const currentTicket = !placed && record.current ? record.value : undefined;
  const ready =
    sameOpening &&
    Boolean(
      ticket &&
      (placed || currentTicket || record.failure) &&
      (placed || failure || (latest.current && latest.value !== undefined)) &&
      list &&
      agents,
    );
  if (!sameOpening) {
    setOpening({ reference, withCard: null });
  } else if (ready && currentTicket && !placed) {
    const { status, trashed } = currentTicket;
    setOpening({
      reference,
      withCard:
        Boolean(state) ||
        (!trashed && (status === "In review" || status === "In progress")),
    });
  }
  const openedWithCard = sameOpening ? opening.withCard : null;
  const dismissedWork = dismissals.some(
    (dismissal) => dismissal.reference === reference,
  );
  const update =
    latest.value === undefined
      ? ticket
        ? (progressSummary(ticket) ?? null)
        : null
      : latest.value;
  const agent = useMemo(
    () => ({
      reference,
      ready,
      openedWithCard,
      state,
      dismissWork,
      dismissedWork,
      reportUnknownAnswer,
      update,
    }),
    [
      reference,
      ready,
      openedWithCard,
      state,
      dismissWork,
      dismissedWork,
      reportUnknownAnswer,
      update,
    ],
  );
  const loading = Boolean(ticket && !ready);
  // What the agents do reaches the page through the contexts alone.
  const page = useMemo(() => children(loading), [children, loading]);
  return (
    <AgentContext value={agent}>
      <RequestedTicketContext
        value={requestedTicket({ reference, ready, openedWithCard, state })}
      >
        {page}
      </RequestedTicketContext>
    </AgentContext>
  );
}

export function TicketAgentHeader({ reference }: { reference: string }) {
  const agent = useContext(AgentContext);
  const inspectingChatId = useContext(InspectingChatId);
  const showingCue =
    agent?.ready &&
    agent.openedWithCard === false &&
    agent.reference === reference &&
    !showsTrackedWork(agent.state);
  const state =
    showingCue &&
    (agent.state?.kind === "working" || agent.state?.kind === "request") &&
    !isSolelyInspectingChat(agent.state, inspectingChatId)
      ? agent.state
      : null;
  const { openChat, setOrigin } = useOpenTicketAgentChat(state, reference);
  if (state?.kind === "request") {
    const label = state.request === "question" ? "Question" : "Approval needed";
    return (
      <Tooltip content="Review the request in Chat">
        <Button
          ref={setOrigin}
          aria-keyshortcuts={ariaKeyShortcuts("ticket-agent-chat")}
          aria-label="Review request"
          aria-description={label}
          variant="attention"
          size="compact-responsive"
          onClick={openChat}
        >
          <span className="ticket-agent-header-long">
            <StatusDot tone="attention" size={6} />
          </span>
          <span className="ticket-agent-header-long">{label}</span>
          <TriangleAlert
            className="ticket-agent-header-short"
            aria-hidden="true"
          />
        </Button>
      </Tooltip>
    );
  }
  if (state?.kind !== "working") return null;
  const working = state.agents[0] ?? state.chat;
  if (!working) return null;
  return (
    <Tooltip content="Working">
      <Badge
        ref={setOrigin}
        variant="record"
        size="compact-responsive"
        role="status"
        aria-label="Working"
      >
        <HarnessMark
          harness={working.harness_id}
          name={working.harness_name}
          decorative
        />
        <span className="ticket-agent-header-long">Working</span>
      </Badge>
    </Tooltip>
  );
}
