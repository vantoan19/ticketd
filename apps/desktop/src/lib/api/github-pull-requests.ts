import { z } from "zod";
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

const watchSchema = z.object({
  key: githubPullRequestSchema,
  observation: z
    .object({
      title: z.string(),
      state: z.enum(["open", "draft", "merged", "closed"]),
      ended_at: z.iso.datetime().nullable(),
      last_checked_at: z.iso.datetime(),
    })
    .nullable(),
  login: z.string().nullable(),
  problem: problemSchema.nullable(),
});

export type GithubPullRequestKey = z.infer<typeof githubPullRequestSchema>;
export type GithubPullRequestWatch = z.infer<typeof watchSchema>;
export type GithubPullRequestRead = "cached" | "if_stale" | "refresh";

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
