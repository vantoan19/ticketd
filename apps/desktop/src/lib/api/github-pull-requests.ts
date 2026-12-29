import { listen } from "@tauri-apps/api/event";
import { g, type Infer } from "@/lib/wire-guard";
import { invoke, structured } from "./bridge-failure";

export const githubPullRequestSchema = g.object({
  repository: g.string(),
  number: g.number().int().positive(),
});

const problemSchema = g.discriminatedUnion("kind", [
  g.object({
    kind: g.enum([
      "github_cli_missing",
      "github_sign_in",
      "github_unavailable",
      "project_login_unavailable",
      "login_changed",
      "access_denied",
      "read_unavailable",
    ]),
  }),
  g.object({
    kind: g.literal("rate_limited"),
    retry_at: g.iso.datetime().nullable(),
  }),
]);

const reviewSchema = g.object({
  decision: g.enum(["approved", "changes_requested", "required"]),
  reviewer: g.string().nullable(),
  submitted_at: g.iso.datetime().nullable(),
  url: g.string().nullable(),
});

const checksSchema = g.object({
  status: g.enum([
    "pending",
    "running",
    "failed",
    "passed",
    "no_checks",
    "unavailable",
  ]),
  head_sha: g.string(),
  revision: g
    .object({
      sha: g.string(),
      source: g.enum(["head", "test_merge"]),
    })
    .nullable(),
  items: g.array(
    g.object({
      id: g.string(),
      name: g.string(),
      state: g.enum([
        "pending",
        "queued",
        "running",
        "waiting",
        "passed",
        "failed",
        "neutral",
        "skipped",
        "cancelled",
        "timed_out",
        "action_required",
        "stale",
        "startup_failure",
        "error",
        "unknown",
      ]),
      url: g.string().nullable(),
    }),
  ),
});

const watchSchema = g.object({
  key: githubPullRequestSchema,
  attempt_order: g.string().regex(/^\d+$/).nullish(),
  observation: g
    .object({
      title: g.string(),
      state: g.enum(["open", "draft", "merged", "closed"]),
      ended_at: g.iso.datetime().nullable(),
      last_checked_at: g.iso.datetime(),
      review: reviewSchema.nullish(),
      checks: checksSchema.nullish(),
    })
    .nullable(),
  fresh_until: g.iso.datetime().nullish(),
  login: g.string().nullable(),
  problem: problemSchema.nullable(),
});

export type GithubPullRequestKey = Infer<typeof githubPullRequestSchema>;
export type GithubPullRequestWatch = Infer<typeof watchSchema>;
export type GithubPullRequestReview = Infer<typeof reviewSchema>;
export type GithubPullRequestChecks = Infer<typeof checksSchema>;
export type GithubPullRequestRead = "cached" | "if_stale" | "refresh";

export async function classifyGithubPullRequest(value: string) {
  return githubPullRequestSchema
    .nullable()
    .parse(await structured(invoke("classify_github_pull_request", { value })));
}

export async function readTicketPullRequests(
  reference: string,
  mode: GithubPullRequestRead,
) {
  return g
    .array(watchSchema)
    .parse(
      await structured(invoke("ticket_pull_requests", { reference, mode })),
    );
}

export function setForegroundPullRequestTicket(
  reference: string,
  foreground: boolean,
) {
  return invoke<void>("set_foreground_pull_request_ticket", {
    reference,
    foreground,
  });
}

export async function listenForPullRequestObservations(
  onChanged: () => void,
): Promise<() => void> {
  if (!("__TAURI_INTERNALS__" in window)) return () => {};
  return listen("pull-request-observations-changed", onChanged);
}
