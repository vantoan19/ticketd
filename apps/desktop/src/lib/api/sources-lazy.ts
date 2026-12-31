import { g, type Infer } from "@/lib/wire-guard";
import {
  publicationAttemptSchema,
  publicationReviewSchema,
} from "./publication";
import {
  extensionConsentSchema,
  previewSchema,
  savedSourceSchema,
} from "./sources";

const summaryPartSchema = g.object({
  text: g.string(),
  emphasis: g.boolean(),
});
export type SummaryPart = Infer<typeof summaryPartSchema>;

const sourceRepositoryRouteSchema = g.object({
  repository: g.string(),
  project_remote: g.string().nullable(),
  project: g.object({ id: g.string(), name: g.string() }).nullable(),
  archived_project_name: g.string().nullable().default(null),
});
export type SourceRepositoryRoute = Infer<typeof sourceRepositoryRouteSchema>;

const projectSourceCandidateSchema = g.object({
  source: g.string(),
  provider: g.string(),
  connection_id: g.string().nullable(),
  name: g.string(),
});
export type ProjectSourceCandidate = Infer<typeof projectSourceCandidateSchema>;

const saveOutcomeSchema = g.object({
  source: savedSourceSchema,
  preview: previewSchema,
});

const connectSourcePreviewSchema = g.object({
  project_id: g.string(),
  project_remote: g.string(),
  provider: g.string(),
  connection_id: g.string().nullable(),
  repository: g.string(),
  source: g.enum(["not_connected", "add_repository", "already_listed"]),
  tickets: g.array(g.string()),
  fingerprint: g.string(),
});
export type ConnectSourcePreview = Infer<typeof connectSourcePreviewSchema>;

const connectSourceMatchCountSchema = g
  .object({ matched: g.number(), complete: g.boolean() })
  .nullable();
export type ConnectSourceMatchCount = NonNullable<
  Infer<typeof connectSourceMatchCountSchema>
>;

const connectSourceOutcomeSchema = g.object({
  repository_added: g.boolean(),
  linked_tickets: g.array(g.string()),
});

const connectionSchema = g.object({ account: g.string() });

const eligibilitySchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("eligible") }),
  g.object({
    kind: g.literal("ineligible"),
    reason: g.enum([
      "trashed",
      "externally_owned",
      "provenance_retained",
      "status",
      "source_not_connected",
      "unsupported",
      "attempt_open",
      "internal_attachments",
      "invalid_destination",
      "destination_not_allowed",
      "preview_required",
    ]),
    message: g.string(),
  }),
]);

/** What publishing would send, exactly, and whether it is allowed. */
const publicationPreviewSchema = g.object({
  reference: g.string(),
  provider: g.string(),
  provider_name: g.string(),
  destination: g.string().nullable(),
  destinations: g.array(g.string()),
  destination_labels: g.record(g.string(), g.string()).optional(),
  title: g.string(),
  body: g.string(),
  /** Identifies this title, description and destination; handed back to publish exactly this. */
  fingerprint: g.string(),
  local: g
    .object({
      activities: g.number().int().nonnegative(),
      plan: g.string().nullable(),
      tags: g.array(g.string()),
      subtickets: g.array(g.string()),
      attachments: g.number().int().nonnegative().default(0),
    })
    .optional(),
  eligibility: eligibilitySchema,
  internal_attachments: g
    .array(g.object({ uri: g.string(), display_name: g.string().nullable() }))
    .default([]),
  attempt: publicationAttemptSchema.nullable(),
});
export type PublicationPreview = Infer<typeof publicationPreviewSchema>;

export const sourcesLazyParsers = {
  publicationPreview: (reply: unknown) => publicationPreviewSchema.parse(reply),
  publicationReview: (reply: unknown) => publicationReviewSchema.parse(reply),
  repositoryRoutes: (reply: unknown) =>
    g.array(sourceRepositoryRouteSchema).parse(reply),
  connection: (reply: unknown) => connectionSchema.parse(reply),
  configurationSummary: (reply: unknown) =>
    g.array(summaryPartSchema).parse(reply),
  projectSourceCandidates: (reply: unknown) =>
    g.array(projectSourceCandidateSchema).parse(reply),
  connectSourcePreview: (reply: unknown) =>
    connectSourcePreviewSchema.parse(reply),
  connectSourceMatchCount: (reply: unknown) =>
    connectSourceMatchCountSchema.parse(reply),
  connectSourceOutcome: (reply: unknown) =>
    connectSourceOutcomeSchema.parse(reply),
  saveOutcome: (reply: unknown) => saveOutcomeSchema.parse(reply),
  extensionConsent: (reply: unknown) => extensionConsentSchema.parse(reply),
};
