import { useState } from "react";
import { useSourceActivity } from "@/features/tickets/source-activity";
import { SourceManage } from "@/features/settings/sources/SourceManage";
import type { SourceEntry } from "@/lib/api/sources";
import {
  CustomSourceEmpty,
  CustomTag,
  ProgramSection,
} from "@/features/settings/sources/CustomSource";
import { SourceCard } from "@/features/settings/sources/SourceCard";
import { MissingSourceRecovery } from "@/features/settings/sources/MissingSourceRecovery";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import {
  afterSourceWrite,
  sourceConnectionPageId,
} from "@/features/settings/sources/source-rows";
import { CircleDot } from "@/features/settings/icons";
import "@/features/settings/sources/sources.css";

/**
 * One source's page. It mounts on first visit with the latest configuration,
 * then stays mounted but hidden while other sections are open, so its draft
 * and preview survive. A restore remounts it (the router keys it).
 */
export function SourcePage({
  entry,
  catalogMissing = false,
  active,
  onBack,
  onChanged,
  onOpen,
  onProjectLinked,
}: {
  entry: SourceEntry;
  catalogMissing?: boolean;
  active: boolean;
  /** Returns to the Ticket sources list. */
  onBack: () => void;
  /** Called after the connection was removed or added, so the catalog can be read again. */
  onChanged?: (added?: SourceEntry) => Promise<void>;
  /** Opens another source's page (a connection just added). */
  onOpen?: (id: SettingsPageId) => void;
  onProjectLinked?: (projectId: string, connection: string) => void;
}) {
  const schedule = useSourceActivity();
  const [adding, setAdding] = useState(false);
  const [visited, setVisited] = useState(active);
  if (active && !visited) setVisited(true);
  if (!visited) return null;
  const openCreated = (source: NonNullable<SourceEntry["saved"]>) => {
    if (onChanged) void onChanged(afterSourceWrite(entry, source));
    else schedule.readCatalog?.();
    if (source.id) onOpen?.(sourceConnectionPageId(source.id));
  };
  const connection = entry.saved?.id;
  const manage = connection ? (
    <SourceManage
      id={connection}
      name={entry.saved?.name ?? entry.source.name}
      sourceName={entry.source.name}
      {...(entry.next_id &&
        !entry.unavailable && { onAdd: () => setAdding(true) })}
      onRemoved={() => {
        void (async () => {
          if (onChanged) await onChanged();
          else schedule.readCatalog?.();
          onBack();
        })();
      }}
    />
  ) : null;
  // A source a person added (not a development link, which keeps its own page).
  const custom = entry.extension !== undefined && !entry.extension.development;
  const linearAgents = connection &&
    entry.source.provider === "linear" &&
    entry.extension?.bundled !== false &&
    onOpen && (
      <SettingsSection title="Agents">
        <SettingsList>
          <SettingsRow
            title="Agents can use Linear too"
            description="Use the same saved API key for tickets and agent tools."
            openText="Plugins"
            onOpen={() => onOpen("plugin-linear")}
          />
        </SettingsList>
      </SettingsSection>
    );
  const program = (
    <ProgramSection
      entry={entry}
      onRemoved={() => {
        void (async () => {
          if (onChanged) await onChanged();
          else schedule.readCatalog?.();
          onBack();
        })();
      }}
    />
  );
  // Another connection to the same source, as a second account: its own form,
  // and its page opens once it is saved.
  if (adding && entry.next_id)
    return (
      <SourceCard
        key={entry.next_id}
        entry={{ ...entry, saved: null }}
        hidden={!active}
        adding={{
          id: entry.next_id,
          onCancel: () => setAdding(false),
          onAdded: (source) => {
            setAdding(false);
            openCreated(source);
          },
        }}
      />
    );
  if (entry.unavailable)
    return active ? (
      <SettingsDrillIn
        parent="ticket-sources"
        onBack={onBack}
        label={entry.saved?.name ?? entry.source.name}
        icon={CircleDot}
        titleAccessory={custom && <CustomTag />}
        lede="The program for this source is missing or has changed, so ticketd can't read it. Its tickets keep their last synced content."
      >
        {manage}
        {custom && program}
      </SettingsDrillIn>
    ) : null;
  if (custom && !entry.saved)
    return (
      <CustomSourceEmpty
        entry={entry}
        catalogMissing={catalogMissing}
        hidden={!active}
        onBack={onBack}
        onRemoved={() => {
          void (async () => {
            if (onChanged) await onChanged();
            else schedule.readCatalog?.();
            onBack();
          })();
        }}
        onConnected={openCreated}
      />
    );
  return (
    <SourceCard
      entry={entry}
      hidden={!active}
      onBack={onBack}
      {...(catalogMissing && {
        missingProgramRecovery: <MissingSourceRecovery entry={entry} />,
      })}
      {...(!entry.saved && entry.next_id && { onCreated: openCreated })}
      manage={
        <>
          {linearAgents}
          {manage}
          {custom && program}
        </>
      }
      {...(custom && { tag: <CustomTag /> })}
      {...(onProjectLinked && { onProjectLinked })}
    />
  );
}
