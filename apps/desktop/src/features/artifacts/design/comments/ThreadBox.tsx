/**
 * What was said about one part, beside it: your words, what the Agent said for this
 * comment, and a line to answer. A reply waits like a comment.
 */
import {
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type Ref,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { AgentFace } from "@/features/agents/AgentFace";
import { useAgents } from "@/features/discussions/use-agents";
import { readReferences } from "@/features/discussions/references";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useChatFeature } from "@/features/chats/use-chats";
import {
  discussions,
  type Discussion,
  type DiscussionEntry,
} from "@/lib/api/discussions";
import { formatDateTime, formatTime } from "@/lib/format";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { PreviewDiscussionContext } from "../../preview-discussion";
import type { DesignQuestion } from "@/lib/api/design-questions";
import { OwnWords, ReadyAnswers } from "../questions/QuestionAnswers";
import { BoxFoot } from "./BoxFoot";
import { sendingWords } from "./part";
import type { Draft } from "./use-draft";
import type { Send } from "./use-send";

type Read = { discussion: Discussion; entries: DiscussionEntry[] };

async function readThread(id: string): Promise<Read> {
  const entries: DiscussionEntry[] = [];
  let offset = 0;
  for (;;) {
    const page = await discussions.thread(id, offset);
    entries.push(...page.entries);
    if (page.next_offset === null)
      return { discussion: page.discussion, entries };
    offset = page.next_offset;
  }
}

function useThread(id: string) {
  const { revision } = useChatFeature();
  const changes = useWorkspaceChange();
  const [asked, setAsked] = useState(0);
  const [read, setRead] = useState<Read | null>(null);
  useEffect(() => {
    let current = true;
    readThread(id).then(
      (found) => current && setRead(found),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [id, revision, changes, asked]);
  // Reading here is reading the Chat's answers.
  useEffect(() => {
    discussions.seen([id]).catch(() => {});
  }, [id, read?.entries.length]);
  return { read, reload: () => setAsked((n) => n + 1) };
}

/** Today by the clock, else by the day. */
function when(value: string) {
  const at = new Date(value);
  if (Number.isNaN(at.getTime())) return value;
  return at.toDateString() === new Date().toDateString()
    ? formatTime(at)
    : at.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

function Voice({
  entry,
  words,
  children,
}: {
  entry: DiscussionEntry;
  /** In place of the entry's own. */
  words?: string | undefined;
  /** Under the words. */
  children?: ReactNode;
}) {
  const agents = useAgents();
  const catalog = useHarnessCatalog();
  const body = words ?? readReferences(entry.body).words;
  const name = entry.editing_agent;
  if (!name)
    return (
      <li className="design-mine">
        <p>{body}</p>
      </li>
    );
  const harness = catalog.find(
    (each) => each.name === name || each.editing_agent_aliases.includes(name),
  );
  return (
    <li className="design-theirs">
      <div>
        {harness ? (
          <HarnessMark harness={harness.id} name={name} decorative />
        ) : (
          <AgentFace
            agent={
              agents?.find((each) => each.name === name) ?? {
                id: name,
                avatar: "",
              }
            }
          />
        )}
        <strong>{name}</strong>
        <Tooltip content={formatDateTime(entry.created_at)}>
          <time dateTime={entry.created_at}>{when(entry.created_at)}</time>
        </Tooltip>
      </div>
      <p>{body}</p>
      {children}
    </li>
  );
}

export function ThreadBox({
  ref,
  id,
  name,
  draft,
  pulling,
  send,
  waiting,
  replying,
  sending,
  state,
  old,
  onAdd,
  onSend,
  onDelete,
  onClose,
  question,
  onAnswer,
}: {
  ref: Ref<HTMLDivElement>;
  id: string;
  name: string;
  draft: Draft;
  pulling: boolean;
  send: Send;
  /** How many comments a Send would take besides this reply. */
  waiting: number;
  /** A reply already waits here. */
  replying: boolean;
  sending: { unconfirmed: boolean } | null;
  /** How the latest request that carries it stands. */
  state: string | null;
  old: boolean;
  onAdd: () => void;
  onSend: () => void;
  onDelete: () => void;
  onClose: () => void;
  /** The thread begins with a question of an Agent. */
  question?: DesignQuestion | undefined;
  onAnswer: (question: DesignQuestion, words: string) => Promise<boolean>;
}) {
  const { read, reload } = useThread(id);
  const { moveTo, fieldPlace } = useContext(PreviewDiscussionContext) ?? {};
  const [failed, setFailed] = useState(false);
  const box = useRef<HTMLDivElement | null>(null);
  const thread = useRef<HTMLUListElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const ready = !!read;
  // The line to answer comes with the thread, and takes the keys, after what
  // already waits there.
  useEffect(() => {
    const element = ready ? field.current : null;
    element?.focus({ preventScroll: true });
    element?.setSelectionRange(element.value.length, element.value.length);
  }, [ready]);
  useEffect(() => box.current?.focus({ preventScroll: true }), []);
  const said = read?.entries.length ?? 0;
  // The newest words are in sight.
  useEffect(() => {
    const element = thread.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [said]);
  const resolved = !!read?.discussion.resolved_at;
  const resolve = (to: boolean) =>
    discussions.setResolved(id, to, crypto.randomUUID()).then(
      () => {
        setFailed(false);
        reload();
      },
      () => setFailed(true),
    );
  const empty = !draft.words.trim();
  const [begunNewest] = useState(() => !old);
  const asking = !old && !resolved && question?.open ? question : null;
  const answer = async (question: DesignQuestion, words: string) => {
    const sent = await onAnswer(question, words);
    const element = box.current;
    const focused = document.activeElement;
    if (
      sent &&
      element &&
      (element.contains(focused) || focused === document.body)
    ) {
      const field = (
        fieldPlace ?? element.closest(".design-viewer")
      )?.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask"]');
      (
        field ??
        element.querySelector<HTMLButtonElement>('button[aria-label="Close"]')
      )?.focus({ preventScroll: true });
    }
    return sent;
  };
  const status = sending
    ? sendingWords(sending)
    : replying
      ? "Waits for Send"
      : state;
  return (
    <div
      ref={(element) => {
        box.current = element;
        if (typeof ref === "function") ref(element);
      }}
      role="dialog"
      aria-label={`Comment on ${name}`}
      tabIndex={-1}
      className="design-box"
      data-float=""
      data-box-part=""
      data-keep-size=""
      data-pulling={pulling || undefined}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        event.preventDefault();
        onClose();
      }}
    >
      <header>
        <span>{name}</span>
        {!old && read && !resolved && (
          <IconButton
            label="Resolve discussion"
            size="icon-compact"
            onClick={() => void resolve(true)}
          >
            <DesktopIcon name="CircleCheck" />
          </IconButton>
        )}
        <IconButton label="Close" size="icon-compact" onClick={onClose}>
          <DesktopIcon name="X" />
        </IconButton>
      </header>
      <ul ref={thread} className="design-thread">
        {read?.entries.map((entry, at) =>
          // A question's words hold its answers too, which stand as buttons.
          at === 0 && question ? (
            <Voice key={entry.id} entry={entry} words={question.question}>
              {asking && (
                <ReadyAnswers
                  question={asking}
                  disabled={send.busy}
                  onAnswer={(words) => void answer(asking, words)}
                />
              )}
            </Voice>
          ) : (
            <Voice key={entry.id} entry={entry} />
          ),
        )}
      </ul>
      {status && (
        <p role="status" className="design-box-state">
          {status}
        </p>
      )}
      {(failed || draft.failed || send.failed) && (
        <p role="alert" className="design-box-state">
          {failed
            ? "Not changed. Try again."
            : draft.failed
              ? "Not saved yet. Keep this box open and try again."
              : asking
                ? "Not sent. Try again."
                : "Not sent. Your comments still wait."}
        </p>
      )}
      {/* A reply begun before a newer version arrived stays writable. */}
      {old && (empty || !begunNewest) ? (
        moveTo &&
        read &&
        !resolved && (
          <div className="design-box-foot design-closed">
            <span />
            <Button
              type="button"
              variant="edge"
              size="compact"
              onClick={() => {
                onClose();
                moveTo.run(id);
              }}
            >
              Move to v{moveTo.number}…
            </Button>
          </div>
        )
      ) : resolved ? (
        <div className="design-box-foot design-closed">
          <DesktopIcon name="CheckCheck" />
          <span>Resolved</span>
          <Button
            type="button"
            variant="edge"
            size="compact"
            onClick={() => void resolve(false)}
          >
            Reopen
          </Button>
        </div>
      ) : asking ? (
        read && (
          <div className="design-reply-own">
            <OwnWords
              question={asking}
              disabled={send.busy}
              focus
              onAnswer={(words) => answer(asking, words)}
            />
          </div>
        )
      ) : (
        !sending &&
        read && (
          <div className="design-reply">
            <div className="design-box-text">
              <textarea
                ref={field}
                rows={1}
                aria-label="Reply"
                placeholder="Reply…"
                value={draft.words}
                onChange={(event) =>
                  draft.change({ words: event.target.value })
                }
                onKeyDown={(event) => {
                  if (event.nativeEvent.isComposing || event.keyCode === 229)
                    return;
                  if (event.key !== "Enter" || event.shiftKey || empty) return;
                  event.preventDefault();
                  event.stopPropagation();
                  if ((event.metaKey || event.ctrlKey) && !draft.note && !old)
                    onSend();
                  else onAdd();
                }}
              />
              {replying && (
                <IconButton
                  label="Delete reply"
                  size="icon-compact"
                  onClick={onDelete}
                >
                  <DesktopIcon name="Trash2" />
                </IconButton>
              )}
            </div>
            {/* The foot comes with the first letter. */}
            {!empty && (
              <BoxFoot
                send={send}
                note={draft.note}
                old={old}
                empty={empty}
                count={waiting + 1}
                addLabel={replying ? "Done" : "Add"}
                onNote={(note) => draft.change({ note })}
                onAdd={onAdd}
                onSend={onSend}
              />
            )}
          </div>
        )
      )}
    </div>
  );
}
