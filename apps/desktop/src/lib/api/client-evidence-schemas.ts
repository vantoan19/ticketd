import { recordOriginSchema } from "@/lib/api/provenance";
import { githubPullRequestSchema } from "./github-pull-requests";
import { lazySchema } from "@/lib/api/lazy-schema";
import { g, type Infer } from "@/lib/wire-guard";

const evidenceVersionSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    kind: g.enum([
      "pull_request",
      "commit",
      "branch",
      "worktree",
      "verification",
    ]),
    name: g.string(),
    value: g.string(),
    updated_at: g.string(),
    editing_agent: g.string().nullable(),
  }),
);
export const evidenceSchema = lazySchema(() =>
  evidenceVersionSchema.extend({
    created_at: g.string(),
    origin: recordOriginSchema.nullish(),
    versions: g.array(evidenceVersionSchema).optional(),
  }),
);
export const linkedPullRequestSchema = lazySchema(() =>
  g.object({
    key: githubPullRequestSchema,
    evidence: g.array(evidenceSchema).min(1),
  }),
);
export const evidencePageSchema = lazySchema(() =>
  g.object({
    items: g.array(evidenceSchema),
    total: g.number().int().nonnegative(),
    proof: g.array(evidenceSchema).default([]),
    ordinary_total: g.number().int().nonnegative().optional(),
    pull_requests: g.array(linkedPullRequestSchema).default([]),
  }),
);
export type Evidence = Infer<typeof evidenceSchema>;
export type LinkedPullRequest = Infer<typeof linkedPullRequestSchema>;
export type EvidenceInput = Pick<
  Evidence,
  "kind" | "name" | "value" | "editing_agent"
>;
