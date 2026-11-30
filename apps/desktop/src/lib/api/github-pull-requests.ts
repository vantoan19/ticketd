import { z } from "zod";
import { listen } from "@tauri-apps/api/event";
import { invoke, structured } from "./bridge-failure";

export const githubPullRequestSchema = z.object({
  repository: z.string(),
  number: z.number().int().positive(),
});

const problemSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.enum([
      "github_cli_missing",
      "github_sign_in",
      "github_unavailable",
      "project_login_unavailable",
      "login_changed",
      "access_denied",
      "read_unavailable",
    ]),
  }),
  z.object({
    kind: z.literal("rate_limited"),
    retry_at: z.iso.datetime().nullable(),
  }),
]);

const reviewSchema = z.object({
  decision: z.enum(["approved", "changes_requested", "required"]),
  reviewer: z.string().nullable(),
  submitted_at: z.iso.datetime().nullable(),
  url: z.string().nullable(),
});

const checksSchema = z.object({
  status: z.enum([
    "pending",
    "running",
    "failed",
    "passed",
    "no_checks",
    "unavailable",
  ]),
  head_sha: z.string(),
  revision: z
    .object({
      sha: z.string(),
      source: z.enum(["head", "test_merge"]),
    })
    .nullable(),
  items: z.array(
    z.object({
      id: z.string(),
      name: z.string(),
      state: z.enum([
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
      url: z.string().nullable(),
    }),
  ),
});

const watchSchema = z.object({
  key: githubPullRequestSchema,
  attempt_order: z.string().regex(/^\d+$/).nullish(),
  observation: z
    .object({
      title: z.string(),
      state: z.enum(["open", "draft", "merged", "closed"]),
      ended_at: z.iso.datetime().nullable(),
      last_checked_at: z.iso.datetime(),
      review: reviewSchema.nullish(),
      checks: checksSchema.nullish(),
    })
    .nullable(),
  fresh_until: z.iso.datetime().nullish(),
  login: z.string().nullable(),
  problem: problemSchema.nullable(),
});

export type GithubPullRequestKey = z.infer<typeof githubPullRequestSchema>;
export type GithubPullRequestWatch = z.infer<typeof watchSchema>;
export type GithubPullRequestReview = z.infer<typeof reviewSchema>;
export type GithubPullRequestChecks = z.infer<typeof checksSchema>;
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
  return z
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
