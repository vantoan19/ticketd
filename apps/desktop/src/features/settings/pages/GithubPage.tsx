import { useId, type ComponentProps } from "react";
import { ChevronRight, CircleDot, UserRound } from "@/features/settings/icons";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { Button } from "@/components/ui/button";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { GithubRepositories } from "@/features/settings/sources/GithubRepositories";
import { SourceRepositoryRoutes } from "@/features/settings/sources/SourceRepositoryRoutes";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { githubRepositoryHost } from "@/features/settings/sources/github-repositories";
import type { GithubHost, GithubIntegration } from "@/lib/api/github";

export function GithubPage({
  integration,
  hidden = false,
  failure,
  readinessFailure = null,
  onCheck,
  onRetryLocal,
  onBack,
  onOpenSourceControl,
  onChanged,
  projectSetup,
}: {
  integration: GithubIntegration | null;
  hidden?: boolean;
  failure: FailureDescription | null;
  readinessFailure?: FailureDescription | null;
  onCheck: () => void;
  onRetryLocal?: () => void;
  onBack: () => void;
  onOpenSourceControl: (host: string) => void;
  onChanged: () => void;
  projectSetup?: ComponentProps<typeof GithubRepositories>["projectSetup"];
}) {
  const importHosts = new Set(
    integration?.repositories.map(({ repository }) =>
      githubRepositoryHost(repository),
    ),
  );
  if (projectSetup)
    importHosts.add(githubRepositoryHost(projectSetup.repository));
  if (importHosts.size === 0) importHosts.add("github.com");
  return (
    <SettingsDrillIn
      hidden={hidden}
      parent="ticket-sources"
      label="GitHub"
      lede="Choose which GitHub issues arrive as tickets."
      icon={CircleDot}
      iconContent={<GithubMark />}
      onBack={onBack}
    >
      {!hidden && (
        <>
          {failure && (
            <FailureAlert
              size="compact"
              failure={failure}
              onRetry={onRetryLocal ?? onCheck}
            />
          )}
          <section className="settings-section" aria-label="GitHub sign-in">
            {readinessFailure && (
              <FailureAlert
                size="compact"
                failure={readinessFailure}
                onRetry={onCheck}
              />
            )}
            <SettingsList>
              {[...importHosts].map((host) => (
                <ImportSignInSummary
                  key={host}
                  host={host}
                  readiness={integration?.hosts.find(
                    (entry) => entry.host.toLowerCase() === host,
                  )}
                  onOpen={() => onOpenSourceControl(host)}
                />
              ))}
            </SettingsList>
          </section>
          {integration && (
            <GithubRepositories
              integration={integration}
              onChanged={onChanged}
              {...(projectSetup && { projectSetup })}
            />
          )}
          {integration && !projectSetup && (
            <SourceRepositoryRoutes
              connection={integration.id}
              hidden={hidden}
              savedKey={integration.repositories
                .map(({ repository }) => repository)
                .join("|")}
              onProjectLinked={onChanged}
            />
          )}
        </>
      )}
    </SettingsDrillIn>
  );
}

function ImportSignInSummary({
  host,
  readiness,
  onOpen,
}: {
  host: string;
  readiness: GithubHost | undefined;
  onOpen: () => void;
}) {
  const description = useId();
  const summary = {
    connected: readiness?.login
      ? `Signed in as ${readiness.login} on ${host}.`
      : `Signed in to ${host}.`,
    not_signed_in: `Sign in for ${host}.`,
    not_installed: `Install the GitHub CLI to sign in for ${host}.`,
    unavailable: `Couldn’t check the GitHub CLI for ${host}.`,
  };
  return (
    <SettingsRow
      leading={
        <SettingsRowTile>
          <UserRound size={18} />
        </SettingsRowTile>
      }
      title="GitHub CLI sign-in"
      description={
        readiness ? summary[readiness.state] : `Check sign-in for ${host}.`
      }
      descriptionId={description}
      trailing={
        <Button
          type="button"
          variant="outline"
          size="sm"
          aria-describedby={description}
          onClick={onOpen}
        >
          Open Source Control <ChevronRight data-icon="inline-end" />
        </Button>
      }
    />
  );
}
