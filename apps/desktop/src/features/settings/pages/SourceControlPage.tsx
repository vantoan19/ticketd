import { useEffect, useEffectEvent } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import {
  SettingsList,
  SettingsListFooter,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { GithubProjectLogin } from "@/features/settings/sources/GithubProjectLogin";
import { GithubSignInRow } from "@/features/settings/sources/GithubSignInRow";
import { githubRepositoryHost } from "@/features/settings/sources/github-repositories";
import {
  getGithubHostReadiness,
  type GithubIntegration,
  type GithubProjectSite,
} from "@/lib/api/github";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { SourceControlTarget } from "@/lib/settings-navigation";
import { useWaitingDelay } from "@/lib/waiting";

export function SourceControlPage({
  hidden,
  integration,
  failure,
  readinessFailure = null,
  target,
  onCheck,
  onRetryLocal,
  onChanged,
}: {
  hidden: boolean;
  integration: GithubIntegration | null;
  failure: FailureDescription | null;
  readinessFailure?: FailureDescription | null;
  target: SourceControlTarget | undefined;
  onCheck: () => void;
  onRetryLocal?: () => void;
  onChanged: () => void;
}) {
  const hostChecked = useEffectEvent(onCheck);
  useEffect(() => {
    if (hidden || !target || target.projectId) return;
    let current = true;
    const reread = () => {
      if (current) hostChecked();
    };
    // Evidence can detect a changed CLI login before the Settings catalog does.
    void getGithubHostReadiness(target.githubHost).then(reread, reread);
    return () => {
      current = false;
    };
  }, [hidden, target]);
  const hosts = integration?.hosts ?? [];
  const projectSites = projectLoginSites(integration);
  const requestedHost = target?.githubHost.toLowerCase();
  const requestedProject = projectSites.find(
    ({ project, host }) =>
      project.id === target?.projectId && host.toLowerCase() === requestedHost,
  );
  const focusHost = hosts.some(
    ({ host }) => host.toLowerCase() === requestedHost,
  );
  const waiting = useWaitingDelay(
    !hidden && hosts.length === 0 && !readinessFailure,
  );
  return (
    <SettingsPage
      {...sectionMeta("source-control")}
      hidden={hidden}
      focusTitle={!focusHost && !requestedProject}
    >
      {!hidden && (
        <SettingsSection
          title={
            <span className="inline-flex items-center gap-2">
              <span className="inline-block size-4">
                <GithubMark />
              </span>
              GitHub
            </span>
          }
          focusTarget
        >
          {failure && (
            <FailureAlert
              size="compact"
              failure={failure}
              onRetry={onRetryLocal ?? onCheck}
            />
          )}
          {readinessFailure && (
            <FailureAlert
              size="compact"
              failure={readinessFailure}
              onRetry={onCheck}
            />
          )}
          <SettingsList>
            {hosts.map((host) => (
              <GithubSignInRow
                key={host.host}
                host={host}
                focusRecovery={
                  !requestedProject && host.host.toLowerCase() === requestedHost
                }
                onChanged={onCheck}
                onCheck={() => {
                  void getGithubHostReadiness(host.host).then(onCheck, onCheck);
                }}
              />
            ))}
            {hosts.length === 0 && !readinessFailure && waiting && (
              <p role="status" className="p-4">
                Checking GitHub CLI sign-in…
              </p>
            )}
            <SettingsListFooter>
              Link a <code className="font-mono">github.com</code> pull request
              in a ticket’s Evidence to watch it. Issue imports are optional.
            </SettingsListFooter>
          </SettingsList>
        </SettingsSection>
      )}
      {projectSites.length > 0 && (
        <SettingsSection title="Project logins">
          <SettingsList>
            {projectSites.map((site) => (
              <GithubProjectLogin
                key={projectSiteKey(site)}
                site={site}
                openEditor={site === requestedProject}
                hidden={hidden}
                restoreFocus={!target}
                onChanged={onChanged}
              />
            ))}
          </SettingsList>
        </SettingsSection>
      )}
    </SettingsPage>
  );
}

function projectSiteKey({ project, host }: GithubProjectSite) {
  return `${project.id}/${host.toLowerCase()}`;
}

function projectLoginSites(integration: GithubIntegration | null) {
  const sites = new Map<string, GithubProjectSite>();
  for (const site of integration?.project_sites_without_rules ?? [])
    sites.set(projectSiteKey(site), site);
  for (const repository of integration?.repositories ?? []) {
    if (!repository.project) continue;
    const site = {
      project: repository.project,
      host: githubRepositoryHost(repository.repository),
      login: repository.project_login,
    };
    sites.set(projectSiteKey(site), site);
  }
  return [...sites.values()].sort(
    (a, b) =>
      a.project.name.localeCompare(b.project.name) ||
      a.host.localeCompare(b.host),
  );
}
