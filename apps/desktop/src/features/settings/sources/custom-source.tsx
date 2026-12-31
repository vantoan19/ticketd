import { ChevronRight, Plus } from "@/features/settings/icons";
import { StatusLabel } from "@/components/ui/status-label";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { useAddCustomSource } from "@/features/settings/sources/use-add-custom-source";
import { homeRelative, withoutVerbatim } from "@/lib/paths";
import { type RegisteredExtension } from "@/lib/api/sources";
import "@/features/settings/settings.css";
import "@/features/settings/sources/custom-source.css";

/**
 * What a program is, as the person reads it: the same core facts in the
 * consent and on the source's page.
 */
export function ProgramFacts({
  extension,
  fromLabel,
  children,
}: {
  extension: Pick<
    RegisteredExtension,
    "id" | "version" | "command" | "hosts" | "origin"
  >;
  children?: React.ReactNode;
  fromLabel: "From" | "Added from";
}) {
  return (
    <dl className="cli-details program-facts">
      <dt>Source</dt>
      <dd>
        <code className="font-mono">{`${extension.id} ${extension.version}`}</code>
      </dd>
      <dt>Runs</dt>
      <dd>
        <code className="whitespace-pre-wrap font-mono">
          {extension.command}
        </code>
      </dd>
      <dt>Connects to</dt>
      <dd>
        {extension.hosts.length > 0 ? (
          <code className="font-mono">{extension.hosts.join(", ")}</code>
        ) : (
          "No hosts declared"
        )}
      </dd>
      {extension.origin && (
        <>
          <dt>{fromLabel}</dt>
          <dd>
            <code className="whitespace-pre-wrap font-mono">
              {fromLabel === "From"
                ? extension.origin
                : homeRelative(withoutVerbatim(extension.origin))}
            </code>
          </dd>
        </>
      )}
      {children}
    </dl>
  );
}

/** The row on Ticket sources that starts adding a custom source. */
export function AddCustomSourceRow({
  disabled = false,
  onAdded,
}: {
  disabled?: boolean;
  onAdded: (id: string) => void;
}) {
  const { choose, busy, refusal, dialog } = useAddCustomSource({ onAdded });
  return (
    <section className="settings-section">
      <SettingsList>
        <SettingsRow
          leading={
            <SettingsRowTile>
              <Plus size={18} />
            </SettingsRowTile>
          }
          title={
            <button
              type="button"
              className="custom-source-add"
              disabled={disabled || busy}
              onClick={() => {
                if (!disabled && !busy) void choose();
              }}
            >
              Add a custom source
            </button>
          }
          description="Choose a folder containing a ticket source extension."
          trailing={
            <span className="custom-source-chevron" aria-hidden="true">
              <ChevronRight size={16} />
            </span>
          }
        />
        {refusal && (
          <SettingsRow
            description={
              <span role="alert">
                <StatusLabel tone="attention">{refusal}</StatusLabel>
              </span>
            }
          />
        )}
      </SettingsList>
      {dialog}
    </section>
  );
}
