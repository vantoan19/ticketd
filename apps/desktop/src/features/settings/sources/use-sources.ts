import { useCallback, useEffect, useRef, useState } from "react";
import { useGithubChecks } from "@/features/settings/github-checks";
import { useSourceActivity } from "@/features/tickets/source-activity";
import {
  combineGithubIntegration,
  getGithubRepositories,
  type GithubIntegration,
  type GithubSavedRepositories,
} from "@/lib/api/github";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { sourcesClient, type SourceEntry } from "@/lib/api/sources";

/**
 * The sources this build offers. Settings shows a source only once the core has
 * reported its connector, so nothing appears while loading or when the list
 * cannot be read. The workspace reads the list once for every view; a view
 * rendered alone reads it itself.
 */
export function useSources(): {
  entries: SourceEntry[];
  github: GithubIntegration | null;
  loading: boolean;
  catalogFailure: FailureDescription | null;
  githubFailure: FailureDescription | null;
  githubReadinessFailure: FailureDescription | null;
  readCatalog: (() => void) | undefined;
  refreshGithubReadiness: ((force?: boolean) => Promise<boolean>) | undefined;
  checkGithubReadiness: (() => void) | undefined;
} {
  const schedule = useSourceActivity();
  const provided = schedule.entries !== null;
  const providedGithub = schedule.github !== undefined;
  const {
    checks: githubChecksState,
    refresh: refreshLocalGithub,
    checkAgain: checkAgainLocalGithub,
  } = useGithubChecks({ readOnShow: !providedGithub });
  const [state, setState] = useState<{
    entries: SourceEntry[];
    savedRepositories: GithubSavedRepositories | null;
    loading: boolean;
    catalogFailure: FailureDescription | null;
    githubFailure: FailureDescription | null;
  }>({
    entries: [],
    savedRepositories: null,
    loading: true,
    catalogFailure: null,
    githubFailure: null,
  });
  const generation = useRef(0);
  const readCatalog = useCallback(() => {
    const id = ++generation.current;
    if (!provided) {
      void sourcesClient.list().then(
        (entries) => {
          if (id === generation.current)
            setState((current) => ({
              ...current,
              entries,
              loading: false,
              catalogFailure: null,
            }));
        },
        (reason: unknown) => {
          if (id === generation.current)
            setState((current) => ({
              ...current,
              loading: false,
              catalogFailure: describeFailure(reason, "load ticket sources"),
            }));
        },
      );
    }
    void getGithubRepositories().then(
      (savedRepositories) => {
        if (id === generation.current)
          setState((current) => ({
            ...current,
            savedRepositories,
            githubFailure: null,
          }));
      },
      (reason: unknown) => {
        if (id === generation.current)
          setState((current) => ({
            ...current,
            githubFailure: describeFailure(reason, "load GitHub settings"),
          }));
      },
    );
    return id;
  }, [provided]);
  useEffect(() => {
    if (providedGithub) return;
    readCatalog();
    return () => {
      generation.current += 1;
    };
  }, [providedGithub, readCatalog]);
  const checkLocalGithub = useCallback(() => {
    void checkAgainLocalGithub();
  }, [checkAgainLocalGithub]);
  const localGithub = combineGithubIntegration(
    state.savedRepositories,
    githubChecksState,
    state.githubFailure !== null,
  );
  const localReadinessFailure =
    githubChecksState.phase === "failed" ? githubChecksState.failure : null;
  return schedule.entries
    ? {
        entries: schedule.entries,
        github: schedule.github === undefined ? localGithub : schedule.github,
        loading: schedule.catalogLoading ?? false,
        catalogFailure: schedule.catalogFailure ?? null,
        githubFailure: providedGithub
          ? (schedule.githubFailure ?? null)
          : state.githubFailure,
        githubReadinessFailure: providedGithub
          ? (schedule.githubReadinessFailure ?? null)
          : localReadinessFailure,
        readCatalog: providedGithub
          ? schedule.readCatalog
          : (schedule.readCatalog ?? readCatalog),
        refreshGithubReadiness: providedGithub
          ? schedule.refreshGithubReadiness
          : refreshLocalGithub,
        checkGithubReadiness: providedGithub
          ? schedule.checkGithubReadiness
          : checkLocalGithub,
      }
    : {
        entries: state.entries,
        github: localGithub,
        loading: state.loading,
        catalogFailure: state.catalogFailure,
        githubFailure: state.githubFailure,
        githubReadinessFailure: localReadinessFailure,
        readCatalog,
        refreshGithubReadiness: refreshLocalGithub,
        checkGithubReadiness: checkLocalGithub,
      };
}
