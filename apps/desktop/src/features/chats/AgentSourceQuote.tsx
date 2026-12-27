/** The record and words a discussion's Chat was asked about, and the way to them. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  SOURCE_WORDS,
  useOpenSource,
} from "@/features/discussions/open-source";
import { useAgentChat } from "@/features/chats/agent-chat-context";
import {
  useAskedPlace,
  useEarlierComments,
} from "@/features/chats/use-agent-records";
import { formatTime } from "@/lib/format";
import "./agent-chat.css";

export function AgentSourceQuote({
  discussionId,
  openTicket,
}: {
  discussionId: string;
  openTicket?: ((reference: string) => void) | null | undefined;
}) {
  const { canOpen, open, viewer } = useOpenSource(openTicket);
  const place = useAskedPlace(discussionId);
  const comments = useEarlierComments(
    discussionId,
    place?.request.question_entry_id,
  );
  const { paused, setContextSlot } = useAgentChat();
  if (!place) return null;
  const name =
    place.title ??
    place.ticket_reference ??
    SOURCE_WORDS[place.source.kind].name;
  return (
    <>
      <div className="agent-source" data-paused={paused ? "" : undefined}>
        <button
          type="button"
          aria-label={`Show in source · ${name}`}
          disabled={!canOpen(place.source.kind, place.ticket_reference)}
          onClick={() =>
            open(
              place.source,
              place.request.discussion_id,
              place.ticket_reference,
            )
          }
        >
          <span className="agent-source-words">
            <span>
              <DesktopIcon name="TextQuote" size={14} />
              {name}
            </span>
            {place.passage && <strong>“{place.passage}”</strong>}
          </span>
          {paused && <DesktopIcon name="ArrowLeft" size={15} />}
        </button>
        {!paused && (
          <div className="agent-source-context" ref={setContextSlot} />
        )}
        {viewer}
      </div>
      {comments?.map((comment) => (
        <div className="agent-comment" key={comment.id}>
          <div className="agent-author">
            <span className="agent-comment-face">
              <DesktopIcon name="UserRound" size={16} />
            </span>
            <strong>You</strong>
            <small>Comment</small>
            <time className="chat-turn-time" dateTime={comment.created_at}>
              {formatTime(new Date(comment.created_at))}
            </time>
          </div>
          <p>{comment.body}</p>
        </div>
      ))}
    </>
  );
}
