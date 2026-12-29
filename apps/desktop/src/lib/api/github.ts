import { Channel } from "@tauri-apps/api/core";
import { g, type Infer } from "@/lib/wire-guard";
import { invoke, structured } from "./bridge-failure";
import { previewSchema } from "./sources";

const hostSchema = g.object({
  host: g.string(),
  state: g.enum(["connected", "not_installed", "not_signed_in", "unavailable"]),
  login: g.string().nullable(),
  message: g.string().nullable(),
});

const repositoryRuleSchema = g.object({
  repository: g.string(),
  assignee: g.string().nullable(),
  labels: g.array(g.string()),
});

const repositorySchema = repositoryRuleSchema.extend({
  project: g.object({ id: g.string(), name: g.string() }).nullable(),
  project_login: g.string().nullable(),
  tracked_tickets: g.number(),
  last_refreshed_at: g.string().nullable(),
  error: g.object({ code: g.string(), message: g.string() }).nullable(),
});

const migrationNoticeSchema = g.object({
  repository: g.string(),
  message: g.string(),
});

const projectSiteSchema = g.object({
  project: g.object({ id: g.string(), name: g.string() }),
  host: g.string(),
  login: g.string().nullable(),
});

const savedRepositoriesSchema = g.object({
  id: g.literal("github"),
  repositories: g.array(repositorySchema),
  project_sites_without_rules: g.array(projectSiteSchema).optional(),
  has_tracked_tickets: g.boolean().optional(),
});

const readinessSnapshotSchema = g.object({
  hosts: g.array(hostSchema),
  migration_notices: g.array(migrationNoticeSchema),
});

export type GithubHost = Infer<typeof hostSchema>;
export type GithubRepositoryRule = Infer<typeof repositoryRuleSchema>;
export type GithubRepository = Infer<typeof repositorySchema>;
export type GithubProjectSite = Infer<typeof projectSiteSchema>;
export type GithubMigrationNotice = Infer<typeof migrationNoticeSchema>;
export type GithubSavedRepositories = Infer<typeof savedRepositoriesSchema>;
export type GithubReadinessSnapshot = Infer<typeof readinessSnapshotSchema>;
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
  codes.onmessage = (value) => onCode(g.string().parse(value));
  return hostSchema.parse(
    await structured(invoke("start_github_sign_in", { host, codes })),
  );
}

export async function cancelGithubSignIn(host: string) {
  await structured(invoke("cancel_github_sign_in", { host }));
}
