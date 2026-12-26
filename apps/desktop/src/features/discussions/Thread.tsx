/** One discussion in the panel: its quote, its messages and the box to answer in. */
import { Tooltip } from "@/components/ui/tooltip";
import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { useChatRequests } from "@/features/chats/use-chats";
import { agentRequests, type AgentRequest } from "@/lib/api/agent-requests";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ChangeTarget } from "@/lib/api/discussion-changes";
import {
  discussionHistory,
  type DiscussionHistory,
} from "@/lib/api/discussion-history";
import {
  discussions,
  type Discussion,
  type DiscussionEntry,
  type NewSelection,
} from "@/lib/api/discussions";
import { formatDateTime, formatTime } from "@/lib/format";
import { AdviceNotes } from "./AdviceNotes";
import { AskComposer } from "./AskComposer";
import { Changes } from "./Changes";
import { unlessSent, useKept } from "./kept";
import { MoveDialog } from "./MoveDialog";
import { CreateTicketForm, Outcomes } from "./Outcomes";
import {
  Issue,
  PanelShell,
  QuoteHeader,
  type PanelChrome,
  type Quote,
} from "./PanelShell";
import {
  readReferences,
  useReferences,
  withReferences,
  type Reference,
} from "./references";
import { RequestStatus } from "./RequestStatus";
import { askOn } from "./surface";
import { useAgents } from "./use-agents";

export type Write = (
  key: string,
  action: string,
  run: (requestId: string) => Promise<unknown>,
) => Promise<boolean>;

/** A File's words for the discussion it pins, which no other source has. */
export type PinnedIssue = {
  /** A warning unless the pin is only somewhere else. */
  icon?: "Info" | undefined;
  title: string;
  text: string;
  actions: ReactNode;
};

export function Thread({
  discussion,
  chrome,
  readOnly,
  selection,
  canSelect = true,
  whole = "Document",
  quote,
  title,
  reloadKey,
  write,
  location,
  issue,
  aboveComposer,
  replies,
  references,
  onResolved,
  onSaved,
  onOpenTicket,
  onLeave,
}: {
  discussion: Discussion;
  chrome: PanelChrome;
  readOnly: boolean;
  /** A passage selected in this thread's own source. */
  selection: NewSelection | null;
  /** False where the source's text is not on screen to select from. */
  canSelect?: boolean;
  /** What a discussion on no passage is on. */
  whole?: string;
  quote: Quote;
  /** The source's own name, where the quote is headed by a part of it. */
  title?: string;
  reloadKey: string;
  write: Write;
  /** What the source shows under the quote, such as a place in a File. */
  location?: ReactNode;
  /** The source's own account of a place that moved. */
  issue?: PinnedIssue | null | undefined;
  /** What the source adds over the box the person writes in. */
  aboveComposer?: ReactNode;
  /** What the source adds under one message, or with no entry under them all. */
  replies?: (
    entry: DiscussionEntry | null,
    requests: AgentRequest[],
  ) => ReactNode;
  /** Records that can go with a message, offered beside the quote. */
  references?: Reference[] | undefined;
  /** Keeps a discussion on screen once it is resolved. */
  onResolved: () => void;
  onSaved: () => void;
  onOpenTicket?: ((reference: string) => void) | undefined;
  /** Closes a viewer that would cover the Chat being opened. */
  onLeave?: (() => void) | undefined;
}) {
  const [creating, setCreating] = useState(false);
  const [moving, setMoving] = useState(false);
  const [entries, setEntries] = useState<DiscussionEntry[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [requests, setRequests] = useState<AgentRequest[]>([]);
  const [history, setHistory] = useState<DiscussionHistory | null>(null);
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const { id, anchor, anchor_state: state, first_entry: first } = discussion;
  const [reply, setReply] = useKept(`reply:${id}`, "");
  const extra = useReferences(id, references);
  // The person chose to answer a discussion whose Chat is not on this computer.
  const [continued, setContinued] = useKept(`continue:${id}`, "");
  const [changeShown, setChangeShown] = useState(false);
  const { requestChat } = useChatRequests();
  const agents = useAgents() ?? [];
  const changed = state.state === "ambiguous" || state.state === "missing";

  useEffect(() => {
    let stale = false;
    agentRequests.list(id).then(
      (list) => {
        if (!stale) setRequests(list);
      },
      (reason: unknown) => {
        if (!stale)
          setFailure(describeFailure(reason, "load the Agent requests"));
      },
    );
    discussionHistory(id).then(
      (found) => {
        if (!stale) setHistory(found);
      },
      // The thread itself still reads; a send decides again in the core.
      () => {
        if (!stale) setHistory(null);
      },
    );
    return () => {
      stale = true;
    };
  }, [id, reloadKey]);

  useEffect(() => {
    let stale = false;
    discussions.thread(id).then(
      (thread) => {
        if (stale) return;
        setEntries(thread.entries);
        setNext(thread.next_offset);
        setFailure(null);
      },
      (reason: unknown) => {
        if (!stale) setFailure(describeFailure(reason, "load the replies"));
      },
    );
    return () => {
      stale = true;
    };
  }, [id, reloadKey]);

  const more = async () => {
    if (next === null) return;
    try {
      const thread = await discussions.thread(id, next);
      setEntries((current) => [
        ...current,
        ...thread.entries.filter(
          (entry) => !current.some((shown) => shown.id === entry.id),
        ),
      ]);
      setNext(thread.next_offset);
    } catch (reason) {
      setFailure(describeFailure(reason, "load the replies"));
    }
  };

  const send = async () => {
    const words = reply.trim();
    if (!words) return false;
    const parent = first?.id ?? null;
    const body = withReferences(words, extra.chosen);
    const saved = await write(
      JSON.stringify(["reply", id, body]),
      "add the reply",
      (requestId) => discussions.reply(id, parent, body, requestId),
    );
    if (saved) {
      setReply(unlessSent(words));
      extra.clear();
    }
    return saved;
  };

  const { kind } = discussion.source;
  const onArtifact = kind === "artifact";
  const target = {
    discussionId: id,
    ...(kind === "attachment"
      ? { documentId: null }
      : askOn(discussion.source)),
    selection: null,
  };
  const ask = async (
    agentId: string,
    excluded: string[],
    change: ChangeTarget | null,
  ) => {
    const words = reply.trim();
    if (!words) return false;
    const question = withReferences(words, extra.chosen);
    const sent = await write(
      JSON.stringify(["ask", id, agentId, excluded, change, question]),
      "send to the Agent",
      (requestId) =>
        agentRequests.send(target, {
          requestId,
          agentId,
          question,
          excluded,
          change,
        }),
    );
    if (sent) {
      setReply(unlessSent(words));
      extra.clear();
    }
    return sent;
  };
  const stop = (requestId: string) =>
    void write(JSON.stringify(["stop", requestId]), "stop the Agent", () =>
      agentRequests.stop(requestId),
    );
  const setResolved = async (resolved: boolean) => {
    onResolved();
    await write(
      JSON.stringify(["resolve", id, resolved]),
      resolved ? "resolve" : "reopen",
      (requestId) => discussions.setResolved(id, resolved, requestId),
    );
  };
  const relocate = (to: NewSelection | null) =>
    write(
      JSON.stringify(["relocate", id, to]),
      "move the comment",
      (requestId) => discussions.relocate(id, to, requestId),
    );
  const openChat = (chatId: string) => {
    onLeave?.();
    requestChat({ kind: "open", chatId, retention: "active" });
  };

  const shown = entries.length ? entries : first ? [first] : [];
  const last = requests.at(-1);
  const resolved = discussion.resolved_at !== null;
  const elsewhere =
    history === "not_on_this_computer" || history === "restored";
  const paused = elsewhere && continued !== history;
  const wholeName =
    discussion.source.kind === "ticket_update" ? "update" : whole;
  const hasMoves = !readOnly && changed;
  const advice = (request: AgentRequest) => (
    <AdviceNotes
      agents={agents}
      key={request.id}
      chatId={request.chat_id}
      requestId={request.id}
      reloadKey={`${reloadKey}:${request.state}`}
      resumable={request.resumable}
      onLeave={onLeave}
      expands={onArtifact}
      leadName={request.agent_name}
      unanswered={
        request.state === "unanswered" || request.state === "unconfirmed"
      }
    />
  );
  const adviceFor = (entry: DiscussionEntry) =>
    requests
      .filter((request) => request.answer_entry_id === entry.id)
      .map(advice);
  const answered = new Set(shown.map((entry) => entry.id));

  // A resolved discussion shows what came of it, not what could still be done.
  const offersChange = changeShown && !resolved;
  const hasResults =
    !onArtifact && (offersChange || discussion.outcomes.length > 0);
  // A continuing message draws no author line to hold the menu.
  let menuAt = shown.length - 1;
  while (
    menuAt > 0 &&
    continuesOwn(shown[menuAt]!, shown[menuAt - 1], requests)
  )
    menuAt -= 1;
  const canCreate = !resolved && !onArtifact;
  const menu = !readOnly && (canCreate || chrome.all) && (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="More actions" size="icon-control">
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {canCreate && (
          <DropdownMenuItem onSelect={() => setCreating(true)}>
            Create ticket
          </DropdownMenuItem>
        )}
        {chrome.all && (
          <DropdownMenuItem onSelect={chrome.all}>
            All discussions
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );

  const composer = (
    <AskComposer
      keptKey={id}
      changeDocumentId={target.documentId}
      target={target}
      defaultAgentId={last?.agent_id ?? null}
      label="Your reply"
      comment="Comment"
      value={reply}
      onChange={setReply}
      onComment={send}
      onAsk={ask}
      contextSlot={slot}
      compact={onArtifact}
      about={{ title: title ?? quote.label, text: quote.text }}
      {...(kind === "attachment" && { quotedFrom: "About this File" })}
      {...(kind === "plan" && { quotedFrom: "About this Plan" })}
      {...(onArtifact && { quotedFrom: "About this Artifact" })}
    />
  );

  return (
    <PanelShell
      chrome={chrome}
      actions={
        <>
          {!readOnly && !resolved && (
            <IconButton
              label="Resolve discussion"
              size="icon-control"
              onClick={() => void setResolved(true)}
            >
              <DesktopIcon name="CircleCheck" />
            </IconButton>
          )}
          {last && !elsewhere && (
            <Button
              type="button"
              variant="edge"
              size="control"
              aria-label="Open Chat"
              onClick={() => openChat(last.chat_id)}
            >
              <DesktopIcon name="Maximize2" size={onArtifact ? 14 : 16} />
              <span>
                <span className="discussion-open-word">Open </span>Chat
              </span>
            </Button>
          )}
        </>
      }
      footer={
        readOnly ? null : resolved ? (
          <div className="discussion-closed discussion-resolved">
            <DesktopIcon name="CheckCheck" />
            Resolved
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() => void setResolved(false)}
            >
              Reopen
            </Button>
          </div>
        ) : paused ? (
          <div className="discussion-closed">
            <span className="discussion-muted">Synced</span>
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() => setContinued(history)}
            >
              <DesktopIcon name="MessageSquare" />
              Comment only
            </Button>
          </div>
        ) : (
          <>
            {aboveComposer}
            {composer}
          </>
        )
      }
    >
      <QuoteHeader
        quote={quote}
        aside={
          extra.button ?? (
            <span ref={setSlot} className="discussion-context-slot" />
          )
        }
      />
      {extra.rows}
      {extra.dialog}
      {location}
      {issue && (
        <Issue
          {...(issue.icon && { icon: issue.icon })}
          title={issue.title}
          text={issue.text}
        >
          {issue.actions}
        </Issue>
      )}
      {!issue && hasMoves && (
        <Issue
          title="Passage changed"
          text={
            canSelect
              ? "Choose the new passage or resolve this discussion."
              : "Open the source to choose a new passage, or resolve this discussion."
          }
        >
          {canSelect ? (
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() => setMoving(true)}
            >
              Move discussion
            </Button>
          ) : (
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() => void relocate(null)}
            >
              Move to whole {wholeName}
            </Button>
          )}
        </Issue>
      )}
      <ol className="discussion-messages">
        {shown.map((entry, index) => (
          <Message
            key={entry.id}
            entry={entry}
            previous={shown[index - 1]}
            requests={requests}
            agents={agents}
            // With no result row to stand beside, the menu is the message's.
            actions={!hasResults && index === menuAt ? menu : null}
            {...(onArtifact && { namesAsked: false, lead: adviceFor(entry) })}
          >
            {!onArtifact && adviceFor(entry)}
            {replies?.(entry, requests)}
          </Message>
        ))}
      </ol>
      {replies?.(null, requests)}
      {next !== null && (
        <Button type="button" variant="ghost" size="control" onClick={more}>
          More replies
        </Button>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      <RequestStatus
        requests={requests}
        agents={agents}
        onStop={stop}
        onReview={openChat}
      />
      {requests
        .filter(
          (request) =>
            !request.answer_entry_id || !answered.has(request.answer_entry_id),
        )
        .map(advice)}
      {elsewhere && paused && (
        <Issue
          icon="Monitor"
          title={
            history === "restored"
              ? "Restored from a backup"
              : "Synced discussion"
          }
          text="You can read replies here. Start a new Chat to continue on this desktop."
        >
          {!readOnly && !resolved && (
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() => setContinued(history)}
            >
              Continue here
            </Button>
          )}
        </Issue>
      )}
      <div className="discussion-results">
        {!resolved && (
          <Changes
            discussionId={id}
            outcomes={discussion.outcomes}
            reloadKey={reloadKey}
            readOnly={readOnly}
            onRecorded={onSaved}
            onShown={setChangeShown}
          />
        )}
        <Outcomes outcomes={discussion.outcomes} onOpenTicket={onOpenTicket} />
        {hasResults && menu}
      </div>
      {creating && !readOnly && (
        <CreateTicketForm
          discussionId={id}
          conclusion={shown.at(-1)?.body ?? ""}
          about={{ title: title ?? quote.label, text: quote.text }}
          onCancel={() => setCreating(false)}
          onSaved={() => {
            setCreating(false);
            onSaved();
          }}
        />
      )}
      {anchor && canSelect && (
        <MoveDialog
          open={moving}
          onOpenChange={setMoving}
          original={anchor.original_quote}
          selection={selection}
          whole={wholeName}
          onMove={relocate}
        />
      )}
    </PanelShell>
  );
}

/** An entry's time of day; an earlier day keeps its date. */
function when(value: string) {
  const at = new Date(value);
  if (Number.isNaN(at.getTime())) return value;
  return at.toDateString() === new Date().toDateString()
    ? formatTime(at)
    : at.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** The words with each saved Agent's handle set apart. */
function mentioned(words: string, agents: Agent[]): ReactNode {
  const handles = new Set(agents.map((agent) => agent.handle));
  return words.split(/(?<=^|\s)(@[\p{L}\p{N}_-]+)/u).map((part, index) =>
    index % 2 && handles.has(part.slice(1).toLowerCase()) ? (
      <span className="discussion-mention" key={index}>
        {part}
      </span>
    ) : (
      part
    ),
  );
}

/** A question put to an Agent right after one's own words continues them. */
function continuesOwn(
  entry: DiscussionEntry,
  previous: DiscussionEntry | undefined,
  requests: AgentRequest[],
) {
  return (
    requests.some((request) => request.question_entry_id === entry.id) &&
    previous !== undefined &&
    !previous.editing_agent &&
    !requests.some((request) => request.answer_entry_id === previous.id)
  );
}

function Message({
  entry,
  previous,
  requests,
  agents,
  actions,
  namesAsked = true,
  lead,
  children,
}: {
  entry: DiscussionEntry;
  previous: DiscussionEntry | undefined;
  requests: AgentRequest[];
  agents: Agent[];
  actions?: ReactNode;
  /** Off where the reply under it already says who was asked. */
  namesAsked?: boolean;
  /** Over the words, such as who was consulted for them. */
  lead?: ReactNode;
  children?: ReactNode;
}) {
  const { words, names } = readReferences(entry.body);
  const question = requests.find(
    (request) => request.question_entry_id === entry.id,
  );
  const answer = requests.find(
    (request) => request.answer_entry_id === entry.id,
  );
  const author = answer
    ? (agents.find((agent) => agent.id === answer.agent_id) ?? {
        id: answer.agent_id,
        name: answer.agent_name,
        handle: null,
        avatar: "",
      })
    : entry.editing_agent
      ? (agents.find((agent) => agent.name === entry.editing_agent) ?? {
          id: entry.editing_agent,
          name: entry.editing_agent,
          handle: null,
          avatar: "",
        })
      : null;
  const handle =
    (question &&
      agents.find((agent) => agent.id === question.agent_id)?.handle) ??
    null;
  // The chip says who was asked, so a typed handle is not said twice.
  const typed =
    handle !== null &&
    new RegExp(`(^|\\s)@${handle}(?![\\p{L}\\p{N}_-])`, "iu").test(words);
  const continues = continuesOwn(entry, previous, requests);

  return (
    <li className="discussion-message" data-continues={continues || undefined}>
      <div className={continues ? "sr-only" : "discussion-author"}>
        {author ? (
          <AgentFace agent={author} />
        ) : (
          <span className="discussion-you" aria-hidden="true">
            <DesktopIcon name="UserRound" />
          </span>
        )}
        <Tooltip content={author?.name ?? "You"} overflowOnly>
          <strong>{author?.name ?? "You"}</strong>
        </Tooltip>
        {author?.handle && (
          <span className="discussion-muted">@{author.handle}</span>
        )}
        {actions}
        <Tooltip content={formatDateTime(entry.created_at)}>
          <time dateTime={entry.created_at}>{when(entry.created_at)}</time>
        </Tooltip>
      </div>
      <div className="discussion-words">
        {lead}
        <p>
          {namesAsked && question && !typed && (
            <>
              <span className="discussion-mention">
                @{handle ?? question.agent_name}
              </span>{" "}
            </>
          )}
          {mentioned(words, agents)}
        </p>
        {names.map((name) => (
          <div key={name} className="discussion-reference">
            <DesktopIcon name="Paperclip" size={14} />
            <span className="truncate">{name}</span>
          </div>
        ))}
        {children}
      </div>
    </li>
  );
}
