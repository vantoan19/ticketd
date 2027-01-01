import { useState } from "react";
import { CircleDot, Trash2 } from "@/features/settings/icons";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { EmptyState } from "@/components/ui/empty-state";
import { useStatusLine } from "@/components/ui/use-status-line";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsListFooter,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { ProgramFacts } from "@/features/settings/sources/custom-source";
import { useAddCustomSource } from "@/features/settings/sources/use-add-custom-source";
import { SourceCard } from "@/features/settings/sources/SourceCard";
import { MissingSourceRecovery } from "@/features/settings/sources/MissingSourceRecovery";
import { SourceIcon } from "@/features/settings/sources/SourceIcon";
import {
  plural,
  signsInWith,
  withArticle,
  sourceItems,
} from "@/features/settings/sources/source-rows";
import { useSourceActivity } from "@/features/tickets/source-activity";
import { recoverRegistrationChange } from "./registration-recovery";
import {
  sourcesClient,
  type SavedSource,
  type SourceEntry,
} from "@/lib/api/sources";

/** The tag beside the name of a source a person added. */
export function CustomTag() {
  return <Badge variant="tag">Custom</Badge>;
}

/**
 * What the program behind a custom source is, and what a person can do with it:
 * add it again when its files changed, or remove it. It lives on the source's
 * page, under its connections.
 */
export function ProgramSection({
  entry,
  onRemoved,
}: {
  entry: SourceEntry;
  /** Called once the program is gone and the catalog has been told. */
  onRemoved: () => void;
}) {
  const { readCatalog } = useSourceActivity();
  const statusLine = useStatusLine();
  const { extension } = entry;
  const id = extension?.id ?? entry.source.provider;
  const name = entry.source.name;
  // Its files changed, or the program is gone altogether.
  const stopped = extension ? extension.stopped : entry.unavailable === true;
  const again = useAddCustomSource({
    expectId: id,
    onAdded: () => void readCatalog?.(),
  });
  // A catalog update can replace the program while its confirmation is open.
  const [confirmation, setConfirmation] = useState<{
    id: string;
    name: string;
    revision: string;
  } | null>(null);
  const [removalResult, setRemovalResult] = useState<"busy" | string | null>(
    null,
  );
  async function remove() {
    if (!confirmation) return;
    setRemovalResult("busy");
    try {
      await sourcesClient.removeExtension(
        confirmation.id,
        confirmation.revision,
      );
    } catch (reason) {
      const error = recoverRegistrationChange(reason, "remove", statusLine);
      if (error) {
        setRemovalResult(error);
        return;
      }
    }
    readCatalog?.();
    setConfirmation(null);
    setRemovalResult(null);
    onRemoved();
  }
  return (
    <SettingsSection title="Program">
      <SettingsList>
        {extension ? (
          <ProgramFacts extension={extension} fromLabel="Added from" />
        ) : null}
        <SettingsListFooter
          actions={
            <>
              {stopped && (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={again.busy}
                  onClick={again.choose}
                >
                  Add again…
                </Button>
              )}
              <Button
                variant="ghost"
                size="sm"
                disabled={!extension}
                onClick={() => {
                  if (!extension) return;
                  setRemovalResult(null);
                  setConfirmation({
                    id,
                    name,
                    revision: extension.approval_revision,
                  });
                }}
              >
                Remove source…
              </Button>
            </>
          }
        >
          {!stopped
            ? "ticketd stops it if its files change, until you add it again."
            : extension
              ? "Its files changed, so ticketd stopped it. It stays stopped until you add it again."
              : "ticketd can’t find this program. It stays stopped until you add it again."}
          {again.refusal && (
            <span role="alert" className="program-refusal">
              {" "}
              {again.refusal}
            </span>
          )}
        </SettingsListFooter>
      </SettingsList>
      {again.dialog}
      {confirmation && (
        <DialogShell
          open
          size="sm"
          onOpenChange={(open) => {
            if (!open && removalResult !== "busy") setConfirmation(null);
          }}
          title={`Remove ${confirmation.name}?`}
          description="ticketd stops running it. Its connections stay saved and can’t sync until you add it again."
          primaryLabel={
            removalResult === "busy" ? "Removing…" : "Remove source"
          }
          primaryIcon={<Trash2 />}
          primaryVariant="destructive"
          blockedReason={removalResult === "busy" ? "Removing…" : null}
          busy={removalResult === "busy"}
          error={
            removalResult !== null && removalResult !== "busy"
              ? removalResult
              : null
          }
          onSubmit={() => void remove()}
        >
          <p className="text-muted-foreground">
            The copy ticketd keeps of {confirmation.name} is deleted. Tickets it
            brought in stay.
          </p>
        </DialogShell>
      )}
    </SettingsSection>
  );
}

/**
 * A custom source with no connection yet: it says so, offers to add one (the
 * program's own form), and shows the program.
 */
export function CustomSourceEmpty({
  entry,
  catalogMissing = false,
  hidden,
  onBack,
  onRemoved,
  onConnected,
}: {
  entry: SourceEntry;
  catalogMissing?: boolean;
  hidden: boolean;
  onBack: () => void;
  onRemoved: () => void;
  /** A connection was saved: show its page. */
  onConnected: (source: SavedSource) => void;
}) {
  const [adding, setAdding] = useState(false);
  const { source } = entry;
  if (adding && entry.next_id)
    return (
      <SourceCard
        entry={entry}
        hidden={hidden}
        {...(catalogMissing && {
          missingProgramRecovery: <MissingSourceRecovery entry={entry} />,
        })}
        adding={{
          id: entry.next_id,
          onCancel: catalogMissing ? onBack : () => setAdding(false),
          onAdded: (source) => {
            setAdding(false);
            onConnected(source);
          },
        }}
      />
    );
  if (catalogMissing)
    return (
      <SettingsDrillIn
        parent="ticket-sources"
        onBack={onBack}
        hidden={hidden}
        label={source.name}
        icon={CircleDot}
        lede="This source was removed. Go back to Ticket sources to add it again."
        children={null}
      />
    );
  const target = source.presentation?.target;
  const signs = signsInWith(entry);
  // "An API token" reads "a Jira API token" here: this page is about one source.
  const phrase = signs.replace(/^An? /, "");
  const named = /^(API )?(key|token)$/i.test(phrase)
    ? withArticle(`${source.name} ${phrase}`)
    : signs;
  const lowered = named.charAt(0).toLowerCase() + named.slice(1);
  const sentence = [
    signs === "No sign-in" ? null : `Sign in with ${lowered}`,
    target
      ? `choose the ${plural(target.label.toLowerCase(), 2)} that come in`
      : "choose what comes in",
  ]
    .filter(Boolean)
    .join(", then ");
  return (
    <SettingsDrillIn
      parent="ticket-sources"
      onBack={onBack}
      hidden={hidden}
      label={source.name}
      icon={CircleDot}
      iconContent={<SourceIcon svg={source.presentation?.icon_svg} size={20} />}
      titleAccessory={<CustomTag />}
      lede={`Your ${source.name} ${sourceItems(source).many} arrive as tickets. Edit them in ${source.name}.`}
    >
      <SettingsSection title="Connections">
        <SettingsList>
          <EmptyState
            icon={<CircleDot size={20} />}
            title="Not connected yet"
            description={`${sentence.charAt(0).toUpperCase()}${sentence.slice(1)}.`}
            action={
              <Button size="sm" onClick={() => setAdding(true)}>
                Add a connection
              </Button>
            }
          />
        </SettingsList>
      </SettingsSection>
      <ProgramSection entry={entry} onRemoved={onRemoved} />
    </SettingsDrillIn>
  );
}
