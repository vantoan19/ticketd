/**
 * A thread on an Artifact, with what a revision request adds to it: the button under
 * the Agent's reply, the version a request made, and where one still waits. Only the
 * saved result says a request was done; no reply is read for it.
 */
import { useEffect, useState, type ComponentProps } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Thread } from "@/features/discussions/Thread";
import type { AgentRequest } from "@/lib/api/agent-requests";
import type { ArtifactView } from "@/lib/api/artifacts";
import { changes, type ChangeRequest } from "@/lib/api/discussion-changes";
import type { DiscussionEntry } from "@/lib/api/discussions";
import { typeIcons } from "../artifact-words";
import type { CommentState } from "./design-states";
import { RevisionDialog } from "./RevisionDialog";
import "./revision.css";

type ThreadProps = ComponentProps<typeof Thread>;

const running = (state: AgentRequest["state"]) =>
  state === "waiting" || state === "working" || state === "unconfirmed";

export function ArtifactThread({
  view,
  onOpenVersion,
  onReviewDraft,
  design,
  ...thread
}: Omit<ThreadProps, "replies"> & {
  view: ArtifactView;
  /** Shows the version a request made, on this Artifact or a separate one. */
  onOpenVersion: (artifactId: string, versionId: string) => void;
  /** Opens the choice a newer version left to the person. */
  onReviewDraft: (draftId: string) => void;
  /** A Design only: how the request that carries this comment stands. */
  design?:
    | {
        state: CommentState | undefined;
        /** The reply each request's result closes. */
        replyOf: ReadonlyMap<string, string>;
        /** Opens the dialog that sends this comment. */
        ask: () => void;
      }
    | undefined;
}) {
  const { discussion, reloadKey, write } = thread;
  // Null until read: whether a revision was already asked for is not known before that.
  const [known, setKnown] = useState<ChangeRequest[] | null>(null);
  const found = known ?? [];
  // The reply a revision is being asked from.
  const [asking, setAsking] = useState<{
    agent: { id: string; name: string };
    suggestion: string;
  } | null>(null);

  useEffect(() => {
    let stale = false;
    changes.list(discussion.id).then(
      (list) => {
        if (!stale)
          setKnown(list.filter(({ target }) => target.kind === "artifact"));
      },
      // The thread still reads, with what was known. Asking waits for the next read.
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [discussion.id, reloadKey]);

  const made = discussion.outcomes.filter((each) => each.kind === "artifact");
  const state = design?.state;
  const canAsk =
    !thread.readOnly && discussion.resolved_at === null && !state?.busy;
  // What a Send led to closes the reply that answers this comment.
  const sentUnder = (outcomeId: string) => design?.replyOf.get(outcomeId);
  // Said under the general answer; otherwise under the thread.
  const stateLine = state?.words && (
    <p className="artifact-state-line">{state.words}</p>
  );

  const version = (outcome: (typeof made)[number]) =>
    outcome.revision ? (
      <button
        type="button"
        key={outcome.id}
        className="artifact-result"
        disabled={!outcome.target}
        onClick={() => onOpenVersion(outcome.target_id, outcome.revision!)}
      >
        <DesktopIcon name={typeIcons[view.artifact_type]} />
        <span>
          {outcome.target
            ? `${outcome.target.title} · ${outcome.target.reference}`
            : "Version not on this computer yet"}
        </span>
        <DesktopIcon name="ArrowUpRight" />
      </button>
    ) : (
      <p key={outcome.id} className="artifact-result-note">
        No new version was created.
      </p>
    );

  const waiting = ({ request, check }: ChangeRequest) => {
    if (check.state === "artifact_stale")
      return (
        <div key={request.id} className="artifact-result-waiting">
          <p>A newer version came first. The draft is kept.</p>
          <Button
            type="button"
            variant="edge"
            size="control"
            onClick={() => onReviewDraft(check.draft_version_id)}
          >
            Review draft
          </Button>
        </div>
      );
    if (check.state === "artifact_waiting")
      return (
        <p key={request.id} className="artifact-result-note">
          A newer version came first. v{check.number} is kept as unfinished
          work: choose Save again on it.
        </p>
      );
    if (check.state === "unchanged" && !running(request.state))
      return (
        <p key={request.id} className="artifact-result-note">
          No version was saved. Open the Chat to see why, then ask again.
        </p>
      );
    return null;
  };

  const replies = (entry: DiscussionEntry | null, requests: AgentRequest[]) => {
    const answerOf = (id: string) =>
      requests.find((each) => each.id === id)?.answer_entry_id ?? null;
    if (!entry)
      // What no reply carries: still unanswered, or made on another computer.
      return (
        <>
          {found.filter((each) => !answerOf(each.request.id)).map(waiting)}
          {made
            .filter((each) => !answerOf(each.id) && !sentUnder(each.id))
            .map(version)}
          {!state?.replyEntryId && stateLine}
        </>
      );
    const latest = requests.reduce(
      (at, each, index) => (each.answer_entry_id ? index : at),
      -1,
    );
    const answer = requests[latest];
    // Asked once: not again from the same reply, nor while one is on its way.
    const asked = requests.some(
      (each, index) =>
        found.some(({ request }) => request.id === each.id) &&
        (index >= latest || running(each.state)),
    );
    return (
      <>
        {made.filter((each) => answerOf(each.id) === entry.id).map(version)}
        {made.filter((each) => sentUnder(each.id) === entry.id).map(version)}
        {state?.replyEntryId === entry.id &&
          (state.general || state.busy) &&
          stateLine}
        {found
          .filter(({ request }) => answerOf(request.id) === entry.id)
          .map(waiting)}
        {canAsk && known && !asked && answer?.answer_entry_id === entry.id && (
          <div>
            <Button
              type="button"
              variant="edge"
              size="control"
              onClick={() =>
                design
                  ? design.ask()
                  : setAsking({
                      agent: { id: answer.agent_id, name: answer.agent_name },
                      suggestion: entry.body,
                    })
              }
            >
              <DesktopIcon name="GitBranch" />
              Request revision…
            </Button>
          </div>
        )}
      </>
    );
  };

  return (
    <>
      <Thread {...thread} replies={replies} />
      {asking && (
        <RevisionDialog
          view={view}
          discussionId={discussion.id}
          write={write}
          {...asking}
          onClose={() => setAsking(null)}
        />
      )}
    </>
  );
}
