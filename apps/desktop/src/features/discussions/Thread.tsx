/** One discussion in the panel, and the box comments are written in. */
import {
  useEffect,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Textarea } from "@/components/ui/textarea";
import {
  discussions,
  type Discussion,
  type DiscussionEntry,
  type NewSelection,
} from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ChangeTarget } from "@/lib/api/discussion-changes";
import { Changes } from "./Changes";
import { agentRequests, type AgentRequest } from "@/lib/api/agent-requests";
import { AskComposer } from "./AskComposer";
import { askOn } from "./surface";
import { useKept } from "./kept";
import { RequestStatus } from "./RequestStatus";
import { CreateTicketForm, Outcomes } from "./Outcomes";
import { ContinuationNotice } from "./ContinuationNotice";

export type Write = (
  key: string,
  action: string,
  run: (requestId: string) => Promise<unknown>,
) => Promise<boolean>;

export function Thread({
  discussion,
  readOnly,
  selection,
  canSelect = true,
  whole = "Document",
  reloadKey,
  write,
  onShow,
  location,
  moves,
  focused,
  onSaved,
  onOpenTicket,
  onLeave,
}: {
  /** Closes a viewer that would cover the Chat being opened. */
  onLeave?: (() => void) | undefined;
  discussion: Discussion;
  readOnly: boolean;
  /** A passage selected in this thread's own source. */
  selection: NewSelection | null;
  /** False where the source's text is not on screen to select from. */
  canSelect?: boolean;
  /** What a discussion on no passage is on. */
  whole?: string;
  reloadKey: string;
  write: Write;
  onShow?: () => void;
  /** Where a source other than a Document says the discussion sits. */
  location?: ReactNode;
  /** That source's actions for moving it. */
  moves?: ReactNode;
  /** Asked for from elsewhere: open it and bring it into view. */
  focused: boolean;
  onSaved: () => void;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const [expanded, setExpanded] = useState(false);
  const [creating, setCreating] = useState(false);
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (focused) row.current?.scrollIntoView?.({ block: "nearest" });
  }, [focused]);
  const [entries, setEntries] = useState<DiscussionEntry[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const { id, anchor, anchor_state: state, first_entry: first } = discussion;
  const [reply, setReply] = useKept(`reply:${id}`, "");
  const [requests, setRequests] = useState<AgentRequest[]>([]);
  // A discussion with an Agent stays open, so its reply is seen when it arrives.
  const showAll = expanded || requests.length > 0 || focused;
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
    return () => {
      stale = true;
    };
  }, [id, reloadKey]);

  useEffect(() => {
    if (!showAll) return;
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
  }, [showAll, id, reloadKey]);

  const more = async () => {
    if (next === null) return;
    try {
      const thread = await discussions.thread(id, next);
      setEntries((current) => [...current, ...thread.entries]);
      setNext(thread.next_offset);
    } catch (reason) {
      setFailure(describeFailure(reason, "load the replies"));
    }
  };

  const send = async () => {
    const words = reply.trim();
    if (!words) return false;
    const parent = first?.id ?? null;
    const saved = await write(
      JSON.stringify(["reply", id, words]),
      "add the reply",
      (requestId) => discussions.reply(id, parent, words, requestId),
    );
    if (saved) setReply("");
    return saved;
  };

  const ask = async (
    agentId: string,
    excluded: string[],
    change: ChangeTarget | null,
  ) => {
    const words = reply.trim();
    if (!words) return false;
    const sent = await write(
      JSON.stringify(["ask", id, agentId, excluded, change, words]),
      "send to the Agent",
      (requestId) =>
        agentRequests.send(target, {
          requestId,
          agentId,
          question: words,
          excluded,
          change,
        }),
    );
    if (sent) setReply("");
    return sent;
  };
  const { kind } = discussion.source;
  const target = {
    discussionId: id,
    ...(kind === "attachment"
      ? { documentId: null }
      : askOn(discussion.source)),
    selection: null,
  };
  const stop = (requestId: string) =>
    void write(JSON.stringify(["stop", requestId]), "stop the Agent", () =>
      agentRequests.stop(requestId),
    );

  const shown = showAll && entries.length ? entries : first ? [first] : [];
  const hidden = discussion.entry_count - 1;

  return (
    <li ref={row} className="document-discussion" data-discussion={id}>
      {location}
      {discussion.source.kind === "ticket_update" && (
        <span className="document-discussion-author">On an update</span>
      )}
      {anchor && (
        <>
          <blockquote>{anchor.original_quote}</blockquote>
          {state.state === "attached" && (
            <Button type="button" variant="link" size="inline" onClick={onShow}>
              Show passage
            </Button>
          )}
        </>
      )}
      {changed && <Badge variant="filled">Source changed</Badge>}
      {discussion.resolved_at && <Badge variant="filled">Resolved</Badge>}
      <ol className="document-discussion-entries">
        {shown.map((entry) => (
          <li key={entry.id}>
            <span className="document-discussion-author">
              {entry.editing_agent ?? "You"}
            </span>
            <p>{entry.body}</p>
          </li>
        ))}
      </ol>
      <ContinuationNotice discussionId={id} reloadKey={reloadKey} />
      {failure && <FailureAlert size="compact" failure={failure} />}
      <RequestStatus
        requests={requests}
        reloadKey={reloadKey}
        onStop={stop}
        onLeave={onLeave}
      />
      {next !== null && showAll && (
        <Button type="button" variant="ghost" size="compact" onClick={more}>
          More replies
        </Button>
      )}
      <Changes
        discussionId={id}
        outcomes={discussion.outcomes}
        reloadKey={reloadKey}
        readOnly={readOnly}
        onRecorded={onSaved}
      />
      <Outcomes outcomes={discussion.outcomes} onOpenTicket={onOpenTicket} />
      <div className="document-discussion-actions">
        {!showAll && (hidden > 0 || !readOnly) && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => setExpanded(true)}
          >
            {hidden > 0
              ? `${hidden} ${hidden === 1 ? "reply" : "replies"}`
              : "Reply"}
          </Button>
        )}
        {!readOnly && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() =>
              void write(
                JSON.stringify(["resolve", id, !discussion.resolved_at]),
                discussion.resolved_at ? "reopen" : "resolve",
                (requestId) =>
                  discussions.setResolved(
                    id,
                    !discussion.resolved_at,
                    requestId,
                  ),
              )
            }
          >
            {discussion.resolved_at ? "Reopen" : "Resolve"}
          </Button>
        )}
        {!readOnly && !creating && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => {
              // The latest reply is the conclusion the ticket starts from.
              setExpanded(true);
              setCreating(true);
            }}
          >
            Create ticket
          </Button>
        )}
        {moves}
        {!readOnly && changed && (
          <>
            {canSelect && (
              <Button
                type="button"
                variant="outline"
                size="compact"
                disabled={!selection}
                title={selection ? undefined : "Select the new text first"}
                onClick={() =>
                  void write(
                    JSON.stringify(["relocate", id, selection]),
                    "move the comment",
                    (requestId) =>
                      discussions.relocate(id, selection, requestId),
                  )
                }
              >
                Move to selection
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={() =>
                void write(
                  JSON.stringify(["relocate", id, null]),
                  "move the comment",
                  (requestId) => discussions.relocate(id, null, requestId),
                )
              }
            >
              Move to whole{" "}
              {discussion.source.kind === "ticket_update" ? "update" : whole}
            </Button>
          </>
        )}
      </div>
      {creating && !readOnly && (hidden <= 0 || entries.length > 0) && (
        <CreateTicketForm
          discussionId={id}
          conclusion={shown.at(-1)?.body ?? ""}
          onCancel={() => setCreating(false)}
          onSaved={() => {
            setCreating(false);
            onSaved();
          }}
        />
      )}
      {showAll && !readOnly && (
        <AskComposer
          keptKey={id}
          changeDocumentId={target.documentId}
          target={target}
          defaultAgentId={requests.at(-1)?.agent_id ?? null}
          label="Your reply"
          comment="Send reply"
          value={reply}
          onChange={setReply}
          onComment={send}
          onAsk={ask}
          {...(discussion.source.kind === "attachment" && {
            quotedFrom: "About this File",
          })}
          {...(kind === "plan" && { quotedFrom: "About this Plan" })}
          placeholder="Reply"
        />
      )}
    </li>
  );
}

export function Composer({
  label,
  submit,
  value,
  placeholder,
  onChange,
  onSubmit,
  children,
  suggestions,
  actions,
  blocked = false,
}: {
  /** The words are kept but cannot be sent as they stand. */
  blocked?: boolean;
  label: string;
  submit: string;
  value: string;
  placeholder: string;
  onChange: (value: string) => void;
  onSubmit: () => Promise<void>;
  children?: ReactNode;
  /** Shown under the box, such as the Agents an "@" could mean. */
  suggestions?: ReactNode;
  /** Shown beside the submit button. */
  actions?: ReactNode;
}) {
  const [busy, setBusy] = useState(false);
  const send = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy || blocked || !value.trim()) return;
    setBusy(true);
    await onSubmit();
    setBusy(false);
  };
  const keys = (event: KeyboardEvent) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey))
      void send(event);
  };
  return (
    <form className="document-discussions-composer" onSubmit={send}>
      {children}
      <Textarea
        aria-label={label}
        className="min-h-16"
        value={value}
        placeholder={placeholder}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={keys}
      />
      {suggestions}
      <div className="document-discussion-actions document-discussions-submit">
        {actions}
        <Button
          type="submit"
          size="compact"
          disabled={busy || blocked || !value.trim()}
        >
          {submit}
        </Button>
      </div>
    </form>
  );
}
