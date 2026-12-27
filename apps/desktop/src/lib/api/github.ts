import { Channel } from "@tauri-apps/api/core";
import { z } from "zod";
import { invoke, structured } from "./bridge-failure";
import { previewSchema } from "./sources";

const hostSchema = z.object({
  host: z.string(),
  state: z.enum(["connected", "not_installed", "not_signed_in", "unavailable"]),
  login: z.string().nullable(),
  message: z.string().nullable(),
});

const repositoryRuleSchema = z.object({
  repository: z.string(),
  assignee: z.string().nullable(),
  labels: z.array(z.string()),
});

const repositorySchema = repositoryRuleSchema.extend({
  project: z.object({ id: z.string(), name: z.string() }).nullable(),
  project_login: z.string().nullable(),
  tracked_tickets: z.number(),
  last_refreshed_at: z.string().nullable(),
  error: z.object({ code: z.string(), message: z.string() }).nullable(),
});

const migrationNoticeSchema = z.object({
  repository: z.string(),
  message: z.string(),
});

const projectSiteSchema = z.object({
  project: z.object({ id: z.string(), name: z.string() }),
  host: z.string(),
  login: z.string().nullable(),
});

const savedRepositoriesSchema = z.object({
  id: z.literal("github"),
  repositories: z.array(repositorySchema),
  project_sites_without_rules: z.array(projectSiteSchema).optional(),
  has_tracked_tickets: z.boolean().optional(),
});

const readinessSnapshotSchema = z.object({
  hosts: z.array(hostSchema),
  migration_notices: z.array(migrationNoticeSchema),
});

export type GithubHost = z.infer<typeof hostSchema>;
export type GithubRepositoryRule = z.infer<typeof repositoryRuleSchema>;
export type GithubRepository = z.infer<typeof repositorySchema>;
export type GithubProjectSite = z.infer<typeof projectSiteSchema>;
export type GithubMigrationNotice = z.infer<typeof migrationNoticeSchema>;
export type GithubSavedRepositories = z.infer<typeof savedRepositoriesSchema>;
export type GithubReadinessSnapshot = z.infer<typeof readinessSnapshotSchema>;
export type GithubIntegration = GithubSavedRepositories &
  GithubReadinessSnapshot;

export function combineGithubIntegration(
  saved: GithubSavedRepositories | null,
  readiness: Pick<GithubReadinessSnapshot, "hosts" | "migration_notices">,
  localFailed = false,
): GithubIntegration | null {
  if (saved)
    return {
      ...saved,
      hosts: readiness.hosts,
      migration_notices: readiness.migration_notices,
    };
  if (
    localFailed &&
    (readiness.hosts.length > 0 || readiness.migration_notices.length > 0)
  )
    return {
      id: "github",
      hosts: readiness.hosts,
      repositories: [],
      migration_notices: readiness.migration_notices,
    };
  return null;
}

export async function getGithubRepositories() {
  return savedRepositoriesSchema.parse(
    await structured(invoke("get_github_repositories")),
  );
}

export async function getGithubReadiness(force = false) {
  return readinessSnapshotSchema.parse(
    await structured(invoke("get_github_readiness", { force })),
  );
}

export async function getGithubHostReadiness(host: string) {
  return hostSchema.parse(
    await structured(invoke("get_github_host_readiness", { host })),
  );
}

export async function previewGithubRepository(rule: GithubRepositoryRule) {
  return previewSchema.parse(
    await structured(invoke("preview_github_repository", { rule })),
  );
}

export async function saveGithubRepository(rule: GithubRepositoryRule) {
  return repositorySchema.parse(
    await structured(invoke("save_github_repository", { rule })),
  );
}

export async function removeGithubRepository(repository: string) {
  await structured(invoke("remove_github_repository", { repository }));
}

export async function setGithubProjectLogin(
  projectId: string,
  host: string,
  login: string | null,
) {
  await structured(
    invoke("set_github_project_login", { projectId, host, login }),
  );
}

export async function signInGithub(
  host: string,
  onCode: (code: string) => void,
) {
  const codes = new Channel<unknown>();
  codes.onmessage = (value) => onCode(z.string().parse(value));
  return hostSchema.parse(
    await structured(invoke("start_github_sign_in", { host, codes })),
  );
}

export async function cancelGithubSignIn(host: string) {
  await structured(invoke("cancel_github_sign_in", { host }));
}
