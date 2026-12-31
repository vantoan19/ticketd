import { useEffect, useId, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { StatusLabel } from "@/components/ui/status-label";
import { IconTile } from "@/components/ui/icon-tile";
import { WaitingGate } from "@/components/ui/waiting";
import type { StatusDotTone } from "@/components/ui/status-dot";
import type { ProjectSourceSetup } from "@/features/projects/ConnectProjectSource";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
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
  afterSourceWrite,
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

const TONES: Record<SourceRowStatus, StatusDotTone> = {
  Connected: "positive",
  "Not connected": "neutral",
  "Needs sign-in": "attention",
  Unavailable: "attention",
  Stopped: "attention",
};

/**
 * Ticket sources: one list of every source, built in or added, with how it is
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
    pausedProgramConnections,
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
    const entry = entries.find(({ source }) => source.provider === opening);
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
        ({ source, next_id, unavailable }) =>
          source.provider === projectSetup.setup.provider &&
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
            void onChanged?.(afterSourceWrite(projectEntry, source));
            if (source.id) projectSetup.onSaved(source.id);
          },
        }}
      />
    );
  }

  const rows = sourceRows(
    entries,
    health,
    github,
    now,
    pausedProgramConnections,
  );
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
            <SettingsList footerTone="recessed">
              <div
                role="list"
                aria-label="Ticket sources"
                aria-busy={loading || checking || undefined}
              >
                {rows.map((row) => (
                  <SourceListRow
                    key={row.id}
                    row={row}
                    onOpen={onOpen}
                    disabled={actionsBlocked}
                  />
                ))}
              </div>
              <SettingsListFooter>
                Connections stay on this computer. Set them up separately on
                other devices.
              </SettingsListFooter>
            </SettingsList>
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

/** A source as a row, like a chat app: its mark, sign-in/what it brings, and state. */
function SourceListRow({
  row,
  onOpen,
  disabled,
}: {
  row: SourceRow;
  onOpen: (id: SettingsPageId) => void;
  disabled: boolean;
}) {
  return (
    <SettingsRow
      role="listitem"
      className="settings-logo-row"
      leading={
        <IconTile>
          {row.entry ? (
            <SourceIcon
              svg={row.entry.source.presentation?.icon_svg}
              size={18}
            />
          ) : (
            <GithubMark />
          )}
        </IconTile>
      }
      title={
        row.development ? (
          <span className="inline-flex flex-wrap items-center gap-1.5">
            {row.name}
            <Badge variant="experimental">Development</Badge>
          </span>
        ) : (
          row.name
        )
      }
      description={[
        row.origin,
        row.signsInWith && row.signsInWith !== row.status
          ? row.signsInWith
          : null,
        row.bringsIn ?? "Nothing yet",
        row.refreshed,
      ]
        .filter(Boolean)
        .join(" · ")}
      trailing={
        <StatusLabel tone={TONES[row.status]} size="caption">
          {row.status}
        </StatusLabel>
      }
      onOpen={() => onOpen(row.id)}
      openDisabled={disabled}
      openLabel={`Open ${row.name}`}
    />
  );
}
