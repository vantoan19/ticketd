import { g, type Infer } from "@/lib/wire-guard";

/** An external issue ticketd created or may have created. */
const publishedIssueSchema = g.object({
  identity: g.object({ provider: g.string(), id: g.string() }),
  locator: g.string(),
  display: g.string(),
  url: g.string(),
});

/** An issue in the destination that may be the one a publication created. */
const publicationCandidateSchema = publishedIssueSchema.extend({
  title: g.string(),
  created_at: g.string(),
  reason: g.enum(["content_match", "created_by_account"]),
});
export type PublicationCandidate = Infer<typeof publicationCandidateSchema>;

/**
 * One try at creating an external issue for a local ticket. `in_flight` and
 * `unresolved` mean the issue may exist and block publishing again.
 */
export const publicationAttemptSchema = g.object({
  id: g.string(),
  reference: g.string(),
  provider: g.string(),
  destination: g.string(),
  destination_label: g.string().optional(),
  title: g.string(),
  body: g.string(),
  state: g.enum(["in_flight", "unresolved", "failed", "succeeded"]),
  started_at: g.string(),
  updated_at: g.string(),
  failure: g.object({ code: g.string(), message: g.string() }).nullable(),
  /** The created issue, when ticketd saw it but could not attach it. */
  issue: publishedIssueSchema.nullable(),
});
export type PublicationAttempt = Infer<typeof publicationAttemptSchema>;

/**
 * What the core knows about an unresolved attempt, what it cannot know, and the
 * actions that are safe. `candidates_complete` is null when no search ran or it
 * failed (see `lookup_failure`); a failed search is never "nothing found".
 */
export const publicationReviewSchema = g.object({
  attempt: publicationAttemptSchema,
  connection_id: g.string().optional(),
  provider_name: g.string(),
  known: g.array(g.string()),
  unknown: g.string(),
  note: g.string(),
  actions: g.array(
    g.object({
      kind: g.enum(["attach", "not_created", "repeat"]),
      available: g.boolean(),
      label: g.string(),
      detail: g.string(),
    }),
  ),
  candidates: g.array(publicationCandidateSchema),
  /** Other issues the account created in the window: shown, never blocking. */
  other_recent: g.array(publicationCandidateSchema),
  candidates_complete: g.boolean().nullable(),
  /** When a search first counts for a "not created" verdict (RFC 3339). */
  search_ready_at: g.string().nullable(),
  lookup_failure: g
    .object({ code: g.string(), message: g.string() })
    .nullable(),
});
export type PublicationReview = Infer<typeof publicationReviewSchema>;

export type PublicationResolution =
  | { kind: "attach"; issue: string | null }
  | { kind: "not_created" }
  | { kind: "repeat"; attempt_id: string };

/** What a person confirmed when settling; unknown fields default to no. */
export type ResolveConfirmation = {
  /** Attach an issue whose text differs from what was sent. */
  acceptDifferentContent?: boolean;
};
