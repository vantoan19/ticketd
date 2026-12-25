/** The record and words a discussion's Chat was asked about, and the way to them. */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  SOURCE_WORDS,
  useOpenSource,
} from "@/features/discussions/open-source";
import { useAskedPlace } from "@/features/chats/use-agent-records";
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
  if (!place) return null;
  const name =
    place.title ??
    place.ticket_reference ??
    SOURCE_WORDS[place.source.kind].name;
  return (
    <div className="agent-source">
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
        <span>
          <DesktopIcon name="TextQuote" size={14} />
          {name}
        </span>
        {place.passage && <strong>“{place.passage}”</strong>}
      </button>
      {viewer}
    </div>
  );
}
