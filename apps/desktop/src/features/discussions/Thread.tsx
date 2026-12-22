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
import { Changes } from "./Changes";
import { CreateTicketForm, Outcomes } from "./Outcomes";
import { RequestChange } from "./RequestChange";

export type Write = (
  key: string,
  action: string,
  run: (requestId: string) => Promise<unknown>,
) => Promise<boolean>;

export function Thread({
  discussion,
  readOnly,
  selection,
  reloadKey,
  write,
  onShow,
  focused,
  onSaved,
  onOpenTicket,
}: {
  discussion: Discussion;
  readOnly: boolean;
  selection: NewSelection | null;
  reloadKey: string;
  write: Write;
  onShow: () => void;
  /** Asked for from elsewhere: open it and bring it into view. */
  focused: boolean;
  onSaved: () => void;
  onOpenTicket?: ((reference: string) => void) | undefined;
}) {
  const [opened, setExpanded] = useState(false);
  const expanded = opened || focused;
  const [creating, setCreating] = useState(false);
  const [asking, setAsking] = useState(false);
  const [asked, setAsked] = useState(0);
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (focused) row.current?.scrollIntoView?.({ block: "nearest" });
  }, [focused]);
  const [entries, setEntries] = useState<DiscussionEntry[]>([]);
  const [next, setNext] = useState<number | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [reply, setReply] = useState("");
  const { id, anchor, anchor_state: state, first_entry: first } = discussion;
  const changed = state.state === "ambiguous" || state.state === "missing";

  useEffect(() => {
    if (!expanded) return;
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
  }, [expanded, id, reloadKey]);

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
    if (!words) return;
    const parent = first?.id ?? null;
    if (
      await write(
        JSON.stringify(["reply", id, words]),
        "add the reply",
        (requestId) => discussions.reply(id, parent, words, requestId),
      )
    )
      setReply("");
  };

  const shown = expanded && entries.length ? entries : first ? [first] : [];
  const hidden = discussion.entry_count - 1;

  return (
    <li ref={row} className="document-discussion">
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
      {failure && <FailureAlert size="compact" failure={failure} />}
      {next !== null && expanded && (
        <Button type="button" variant="ghost" size="compact" onClick={more}>
          More replies
        </Button>
      )}
      <Changes
        discussionId={id}
        outcomes={discussion.outcomes}
        reloadKey={`${reloadKey}:${asked}`}
        readOnly={readOnly}
        onRecorded={onSaved}
      />
      <Outcomes outcomes={discussion.outcomes} onOpenTicket={onOpenTicket} />
      <div className="document-discussion-actions">
        {!expanded && (hidden > 0 || !readOnly) && (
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
        {!readOnly && !asking && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => setAsking(true)}
          >
            Request change
          </Button>
        )}
        {!readOnly && !creating && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => setCreating(true)}
          >
            Create ticket
          </Button>
        )}
        {!readOnly && changed && (
          <>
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
                  (requestId) => discussions.relocate(id, selection, requestId),
                )
              }
            >
              Move to selection
            </Button>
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
              Move to whole Document
            </Button>
          </>
        )}
      </div>
      {asking && !readOnly && (
        <RequestChange
          discussionId={id}
          documentId={discussion.source.id}
          onCancel={() => setAsking(false)}
          onSaved={() => {
            setAsking(false);
            setAsked((value) => value + 1);
            onSaved();
          }}
        />
      )}
      {creating && !readOnly && (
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
      {expanded && !readOnly && (
        <Composer
          label="Your reply"
          submit="Send reply"
          value={reply}
          onChange={setReply}
          onSubmit={send}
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
}: {
  label: string;
  submit: string;
  value: string;
  placeholder: string;
  onChange: (value: string) => void;
  onSubmit: () => Promise<void>;
  children?: ReactNode;
}) {
  const [busy, setBusy] = useState(false);
  const send = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy || !value.trim()) return;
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
      <Button type="submit" size="compact" disabled={busy || !value.trim()}>
        {submit}
      </Button>
    </form>
  );
}
