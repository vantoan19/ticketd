import type { PlanEvent } from "@/lib/api/plan-records";

const kindWords = {
  pull_request: "Pull request",
  commit: "Commit",
  branch: "Branch",
  worktree: "Worktree",
  verification: "Verification",
} as const;

/** Who did it: the agent that wrote it, or the person. */
export function eventActor(event: PlanEvent): string {
  return event.editing_agent ?? "You";
}

/** The sentence after the actor, and the monospace detail beside it, if any. */
export function eventSentence(event: PlanEvent): {
  text: string;
  detail?: string;
} {
  switch (event.kind) {
    case "plan_renamed":
      return { text: `renamed the Plan to ${event.to}` };
    case "plan_purpose_changed":
      return { text: "updated the Plan purpose" };
    case "plan_review_chosen":
      return {
        text: event.once
          ? "chose to review once, at the end"
          : "chose to review ticket by ticket",
      };
    case "plan_result_accepted":
      return { text: "accepted the result" };
    case "plan_change_asked":
      return { text: "asked for a change", detail: event.reference };
    case "plan_spec_changed":
      return {
        text: !event.to
          ? "cleared the Plan spec"
          : `${event.from ? "changed" : "set"} the Plan spec to ${event.to_heading ?? "a Document"}`,
      };
    case "plan_archived_or_reactivated":
      return {
        text: event.archived ? "archived this Plan" : "reactivated this Plan",
      };
    case "plan_evidence_changed":
      return {
        text: event.added ? "added Plan evidence" : "removed Plan evidence",
        detail: `${kindWords[event.evidence_kind]} · ${event.name}`,
      };
  }
}
