import { useEffect, useId, useState } from "react";
import { ChevronRight } from "@/features/settings/icons";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { StatusLabel } from "@/components/ui/status-label";
import { IconTile } from "@/components/ui/icon-tile";
import { WaitingGate } from "@/components/ui/waiting";
import type { StatusDotTone } from "@/components/ui/status-dot";
import type { ProjectSourceSetup } from "@/features/projects/ConnectProjectSource";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import {
  sectionMeta,
  type SettingsPageId,
} from "@/features/settings/settings-sections";
import { AddCustomSourceRow } from "@/features/settings/sources/custom-source";
import { SourceCard } from "@/features/settings/sources/SourceCard";
import { MissingSourceRecovery } from "@/features/settings/sources/MissingSourceRecovery";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { SourceIcon } from "@/features/settings/sources/SourceIcon";
import {
  sourcePageId,
  sourceRows,
  type SourceRow,
  type SourceRowStatus,
} from "@/features/settings/sources/source-rows";
import { useSources } from "@/features/settings/sources/use-sources";
import { useSourceActivity } from "@/features/tickets/source-activity";
import { useNow } from "@/lib/use-now";
import { useWaitingDelay } from "@/lib/waiting";
import type { SavedSource, SourceEntry } from "@/lib/api/sources";
import "@/features/settings/pages/sources-table.css";

const TONES: Record<SourceRowStatus, StatusDotTone> = {
  Connected: "positive",
  "Not connected": "neutral",
  "Needs sign-in": "attention",
  Unavailable: "attention",
};

/**
 * Ticket sources: one table of every source, built in or added, with how it is
 * doing. A row opens that source's page in place; connecting, renaming and
 * removing happen there.
 */
export function SourcesPage({
  active = true,
  onOpen,
  onChanged,
  projectSetup,
}: {
  active?: boolean;
  onOpen: (id: SettingsPageId) => void;
  onChanged?: ((added?: SourceEntry) => Promise<void>) | undefined;
  projectSetup?: {
    setup: ProjectSourceSetup;
    onSaved: (connection: string) => void;
    onCancel: () => void;
  };
}) {
  const {
    entries,
    github,
    loading,
    catalogFailure,
    githubFailure,
    githubReadinessFailure,
    readCatalog,
    checkGithubReadiness,
  } = useSources();
  const {
    sources: health,
    checkCatalogForPage,
    checkedCatalogPage,
  } = useSourceActivity();
  const page = useId();
  const checkCatalog =
    active && !projectSetup ? checkCatalogForPage : undefined;
  const checking = checkCatalog !== undefined && checkedCatalogPage !== page;
  const blocked = checkCatalog !== undefined && catalogFailure !== null;
  useEffect(() => checkCatalog?.(page), [checkCatalog, page]);
  // A source just added opens once the catalog lists it.
  const [opening, setOpening] = useState<string | null>(null);
  useEffect(() => {
    if (!active || !opening || checking || blocked) return;
    const entry = entries.find(
      ({ connector }) => connector.provider === opening,
    );
    if (!entry) return;
    // The page leaves with the navigation, so there is nothing to reset.
    onOpen(sourcePageId(entry));
  }, [active, opening, checking, blocked, entries, onOpen]);
  const now = useNow();
  const waiting = useWaitingDelay(loading || checking);
  const projectPage =
    projectSetup &&
    JSON.stringify([projectSetup.setup.projectId, projectSetup.setup.provider]);
  const currentProjectEntry = projectSetup
    ? entries.find(
        ({ connector, next_id, unavailable }) =>
          connector.provider === projectSetup.setup.provider &&
          next_id &&
          !unavailable,
      )
    : undefined;
  const [activeProjectEntry, setActiveProjectEntry] = useState<{
    page: string;
    entry: SourceEntry;
  } | null>(null);
  if (
    projectPage &&
    currentProjectEntry &&
    (activeProjectEntry?.page !== projectPage ||
      activeProjectEntry.entry !== currentProjectEntry)
  )
    setActiveProjectEntry({ page: projectPage, entry: currentProjectEntry });
  else if (activeProjectEntry && activeProjectEntry.page !== projectPage)
    setActiveProjectEntry(null);
  const projectEntry =
    currentProjectEntry ??
    (activeProjectEntry && activeProjectEntry.page === projectPage
      ? activeProjectEntry.entry
      : null);

  if (projectSetup && projectEntry?.next_id) {
    return (
      <SourceCard
        key={projectPage}
        entry={{ ...projectEntry, saved: null }}
        {...(!currentProjectEntry && {
          missingProgramRecovery: (
            <MissingSourceRecovery entry={projectEntry} />
          ),
        })}
        initialRepository={projectSetup.setup.repository}
        adding={{
          id: projectEntry.next_id,
          onCancel: projectSetup.onCancel,
          onAdded: (source: SavedSource) => {
            void onChanged?.({ ...projectEntry, saved: source });
            if (source.id) projectSetup.onSaved(source.id);
          },
        }}
      />
    );
  }

  const rows = sourceRows(entries, health, github, now);
  const actionsBlocked = loading || checking || blocked;
  const firstRead = rows.length === 0 && (loading || checking);
  const failure = catalogFailure ?? githubFailure;
  const retry =
    catalogFailure && checkCatalog
      ? () => void checkCatalog(page)
      : readCatalog;
  return (
    <SettingsPage {...sectionMeta("ticket-sources")}>
      {failure && (
        <FailureAlert
          size="compact"
          failure={failure}
          {...(retry && { onRetry: retry })}
        />
      )}
      {githubReadinessFailure && (
        <FailureAlert
          size="compact"
          failure={githubReadinessFailure}
          {...(checkGithubReadiness && { onRetry: checkGithubReadiness })}
        />
      )}
      {firstRead ? (
        <WaitingGate when={waiting}>
          <p role="status">Loading sources…</p>
        </WaitingGate>
      ) : blocked && rows.length === 0 ? null : (
        <>
          {projectSetup && (
            <p>
              Source setup is unavailable.{" "}
              <Button
                variant="link"
                size="inline"
                onClick={projectSetup.onCancel}
              >
                Return to project
              </Button>
            </p>
          )}
          <section className="settings-section">
            <table
              className="sources-table"
              aria-busy={loading || checking || undefined}
            >
              <caption className="sr-only">Ticket sources</caption>
              <thead>
                <tr>
                  <th scope="col">Source</th>
                  <th scope="col">Status</th>
                  <th scope="col" className="sources-table-signs">
                    Signs in with
                  </th>
                  <th scope="col">Brings in</th>
                  <th scope="col">
                    <span className="sr-only">Open</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <SourceTableRow
                    key={row.id}
                    row={row}
                    onOpen={onOpen}
                    disabled={actionsBlocked}
                  />
                ))}
              </tbody>
              <tfoot>
                <tr>
                  <td colSpan={5}>
                    Connections stay on this computer. Set them up separately on
                    other devices.
                  </td>
                </tr>
              </tfoot>
            </table>
          </section>
          <AddCustomSourceRow
            disabled={actionsBlocked}
            onAdded={(id) => {
              if (checkCatalog) checkCatalog(page);
              else readCatalog?.();
              setOpening(id);
            }}
          />
        </>
      )}
    </SettingsPage>
  );
}

function SourceTableRow({
  row,
  onOpen,
  disabled,
}: {
  row: SourceRow;
  onOpen: (id: SettingsPageId) => void;
  disabled: boolean;
}) {
  return (
    <tr onClick={disabled ? undefined : () => onOpen(row.id)}>
      <th scope="row">
        <button
          type="button"
          className="sources-table-open"
          disabled={disabled}
          onClick={(event) => {
            event.stopPropagation();
            if (!disabled) onOpen(row.id);
          }}
        >
          <IconTile>
            {row.entry ? (
              <SourceIcon
                svg={row.entry.connector.presentation?.icon_svg}
                size={18}
              />
            ) : (
              <GithubMark />
            )}
          </IconTile>
          <span className="sources-table-name">
            <span className="sources-table-name-line">
              {row.name}
              {row.development && (
                <Badge variant="experimental">Development</Badge>
              )}
            </span>
            <span className="sources-table-sub">{row.origin}</span>
          </span>
        </button>
      </th>
      <td>
        <StatusLabel tone={TONES[row.status]}>{row.status}</StatusLabel>
      </td>
      <td className="sources-table-signs">{row.signsInWith}</td>
      <td>
        {row.bringsIn ? (
          <span className="sources-table-brings">
            {row.bringsIn}
            {row.refreshed && (
              <span className="sources-table-sub">{row.refreshed}</span>
            )}
          </span>
        ) : (
          <span className="sources-table-none">Nothing yet</span>
        )}
      </td>
      <td className="sources-table-end">
        <span className="sources-table-chevron">
          <ChevronRight size={16} aria-hidden="true" />
        </span>
      </td>
    </tr>
  );
}
