/** On a ticket made from a discussion: the words it was about, and the way back. */
import { useEffect, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { RailSection } from "@/features/tickets/RailSection";
import {
  discussions,
  type TicketDiscussionOrigin,
} from "@/lib/api/discussions";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useOpenSource } from "./open-source";
import "./discussions.css";

export function TicketOrigins({
  reference,
  revision,
}: {
  reference: string;
  /** Changes when the stored ticket does. */
  revision: string | number;
}) {
  const changes = useWorkspaceChange();
  const { canOpen, open, viewer } = useOpenSource();
  const [version, setVersion] = useState(0);
  const [loaded, setLoaded] = useState<{
    reference: string;
    origins: TicketDiscussionOrigin[];
  } | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);

  useEffect(() => {
    let stale = false;
    discussions.ticketOrigins(reference).then(
      (origins) => {
        if (stale) return;
        setLoaded({ reference, origins });
        setFailure(null);
      },
      (reason: unknown) => {
        if (!stale)
          setFailure(
            describeFailure(reason, "load the originating discussion"),
          );
      },
    );
    return () => {
      stale = true;
    };
  }, [reference, revision, changes, version]);

  if (failure)
    return (
      <FailureAlert
        size="compact"
        failure={failure}
        onRetry={() => setVersion((value) => value + 1)}
      />
    );
  if (loaded?.reference !== reference || !loaded.origins.length) return null;
  return (
    <RailSection label="From discussion">
      <ul className="ticket-origins">
        {loaded.origins.map(({ outcome, discussion, source_title }) => {
          const state = discussion.anchor_state.state;
          return (
            <li key={outcome.id}>
              {outcome.quote && <blockquote>{outcome.quote}</blockquote>}
              {discussion.first_entry && <p>{discussion.first_entry.body}</p>}
              {(state === "missing" ||
                state === "ambiguous" ||
                state === "changed") && (
                <Badge variant="filled">Source changed</Badge>
              )}
              {state === "unavailable" && (
                <Badge variant="filled">File unavailable</Badge>
              )}
              <Button
                type="button"
                variant="link"
                size="inline"
                disabled={!canOpen(discussion.source.kind)}
                onClick={() => open(discussion.source, discussion.id)}
              >
                Open discussion in {source_title}
              </Button>
            </li>
          );
        })}
      </ul>
      {viewer}
    </RailSection>
  );
}
