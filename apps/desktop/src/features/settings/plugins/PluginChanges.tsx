import type { ReactNode } from "react";
import type { DesktopIconName } from "@/components/ui/desktop-icon";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { formatDay, plural } from "@/lib/format";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginLogos,
  PluginProgram,
  PluginUpdateReview,
} from "@/lib/api/plugin-folders";

import {
  CodeText,
  PluginPart,
  PluginPartLine,
  PluginParts,
} from "./PluginParts";
import {
  capitalize,
  destinations,
  serviceName,
  sourceTitle,
  toolWords,
} from "./plugin-folder-words";
import { connectorLogo } from "./connector-logos";
import { LogoMark } from "./PluginsPicture";
import { programCommand } from "./plugin-program-command";

export type PluginChangeSet = PluginUpdateReview["changes"] & {
  /** The approved files, when this computer still has their description. */
  installed?: PluginFolder | undefined;
  changedAt?: string | undefined;
};

type ServerChange = PluginChangeSet["servers"][number];
type ToolKind = PluginFolderServer["tools"][string]["kind"];

/** One row for each thing the new files change about an approved plugin. */
export function PluginChanges({
  folder,
  previous,
  installed,
  changedAt,
  changed_files: files,
  logo_changed: logoChanged,
  servers,
  logos,
}: PluginChangeSet & {
  folder: PluginFolder;
  /** The new files' images. */
  logos?: PluginLogos | undefined;
}) {
  const programs = folder.servers.flatMap(({ name, program }) =>
    program && !servers.find((change) => change.name === name)?.command
      ? [program]
      : [],
  );
  const runsCode = folder.servers.some(({ program }) => program);
  return (
    <SettingsSection
      level={3}
      title={
        changedAt ? `What changed on ${formatDay(changedAt)}` : "What changed"
      }
    >
      <PluginParts>
        {previous && previous.display_name !== folder.display_name && (
          <PluginPart
            icon="Plug"
            name={`Now called ${folder.display_name}`}
            badge="Changed"
            kind="Plugin"
          >
            <PluginPartLine icon="Undo2">
              It was {previous.display_name}
            </PluginPartLine>
          </PluginPart>
        )}
        {previous && previous.publisher !== folder.publisher && (
          <PluginPart
            icon="UserRound"
            name={
              folder.publisher
                ? `Now by ${folder.publisher}`
                : "No longer lists a publisher"
            }
            badge="Changed"
            kind="Plugin"
          >
            <PluginPartLine icon="Undo2">
              {previous.publisher
                ? `It was by ${previous.publisher}`
                : "It listed no publisher"}
            </PluginPartLine>
          </PluginPart>
        )}
        {logoChanged && (
          <LogoChange
            mark={
              logos?.plugin && (
                <LogoMark
                  logo={logos.plugin}
                  fallback={<DesktopIcon name="Package" size={14} />}
                />
              )
            }
            gone={!logos?.plugin}
            kind="Plugin"
          />
        )}
        {servers.map((change) => (
          <ServerChanges
            key={change.name}
            change={change}
            folder={folder}
            installed={installed}
            logos={logos}
          />
        ))}
        {files > 0 && (
          <PluginPart
            icon="FileDiff"
            name={plural(files, "file")}
            kind={runsCode ? "Program" : "Files"}
          >
            {programs.map((program, index) => (
              <PluginPartLine key={index} icon="Check">
                Still runs <CodeText>{programCommand(program)}</CodeText>
              </PluginPartLine>
            ))}
          </PluginPart>
        )}
      </PluginParts>
    </SettingsSection>
  );
}

function ServerChanges({
  change,
  folder,
  installed,
  logos,
}: {
  change: ServerChange;
  folder: PluginFolder;
  installed: PluginFolder | undefined;
  logos: PluginLogos | undefined;
}) {
  const server = folder.servers.find(({ name }) => name === change.name);
  const before = installed?.servers.find(({ name }) => name === change.name);
  const added = installed !== undefined && !before;
  const kind = (label: string) =>
    folder.servers.length > 1 ? `${label} · ${change.name}` : label;
  const keptHosts = (server?.hosts ?? []).filter(
    (host) => !change.added_hosts.includes(host),
  );
  const stillConnects = keptHosts.length > 0 && (
    <PluginPartLine icon="Check">
      Still connects to <Codes values={keptHosts} />
    </PluginPartLine>
  );
  return (
    <>
      {server && (change.reconnect || added) && (
        <PluginPart
          icon="Plug"
          name={serviceName(folder, server)}
          badge={added && "New"}
          kind="Connector"
        >
          {change.reconnect && (
            <PluginPartLine icon="RefreshCw">
              Reconnect after approval
            </PluginPartLine>
          )}
          {destinations(server).length > 0 && (
            <PluginPartLine icon="Globe">
              Connects to <Codes values={destinations(server)} />
            </PluginPartLine>
          )}
          <PluginPartLine icon="KeyRound">
            {server.sign_in_fields.length > 0
              ? `Asks for ${server.sign_in_fields
                  .map(({ title, secret }) =>
                    secret ? `${title} (secret)` : title,
                  )
                  .join(", ")}`
              : "No sign-in fields"}
          </PluginPartLine>
        </PluginPart>
      )}
      {change.logo_changed && (
        <LogoChange
          mark={
            connectorLogo(logos, change.name) && (
              <LogoMark
                logo={connectorLogo(logos, change.name)}
                fallback={<DesktopIcon name="Plug" size={14} />}
              />
            )
          }
          gone={!logos?.servers[change.name]}
          kind={kind("Connector")}
        />
      )}
      {change.items && (
        <PluginPart
          icon="CircleDot"
          name={sourceTitle({ items: change.items.after ?? undefined })}
          badge="Changed"
          kind={kind("Ticket source")}
        >
          <PluginPartLine icon="ArrowRight">
            Now brings in {change.items.after?.many ?? "issues"}
          </PluginPartLine>
          <PluginPartLine icon="Undo2">
            It was {change.items.before?.many ?? "issues"}
          </PluginPartLine>
        </PluginPart>
      )}
      <ToolChanges
        ids={change.new_tools}
        tools={server?.tools}
        badge="New"
        kind={kind("Tool")}
      />
      <ToolChanges
        ids={change.changed_tools}
        tools={server?.tools}
        badge="Changed"
        kind={kind("Tool")}
      />
      <ToolChanges
        ids={change.removed_tools}
        badge="Removed"
        kind={kind("Tool")}
      />
      {!added &&
        change.added_hosts.map((host) => (
          <PluginPart
            key={host}
            icon="Globe"
            name={
              <>
                Connects to <CodeText>{host}</CodeText>
              </>
            }
            badge="New"
            kind={kind("Network")}
          >
            {stillConnects}
          </PluginPart>
        ))}
      {change.removed_hosts.map((host) => (
        <PluginPart
          key={host}
          icon="Globe"
          name={
            <>
              No longer connects to <CodeText>{host}</CodeText>
            </>
          }
          badge="Removed"
          kind={kind("Network")}
        >
          {stillConnects}
        </PluginPart>
      ))}
      {change.command && (
        <ProgramChange kind={kind("Program")} {...change.command} />
      )}
    </>
  );
}

/** A new logo shows the new mark. A plugin that drops its logo goes back to its icon. */
function LogoChange({
  mark,
  gone,
  kind,
}: {
  mark: ReactNode;
  gone: boolean;
  kind: string;
}) {
  return (
    <PluginPart
      icon="Image"
      mark={mark || undefined}
      name="Logo"
      badge="Changed"
      kind={kind}
    >
      <PluginPartLine icon={gone ? "Ban" : "ArrowRight"}>
        {gone ? "Logo removed" : "New logo"}
      </PluginPartLine>
    </PluginPart>
  );
}

const effect = {
  read: "Reads.",
  send: "Sends or changes.",
  change: "Sends or changes.",
  delete: "Deletes.",
} satisfies Record<NonNullable<ToolKind>, string>;

function ToolChanges({
  ids,
  tools,
  badge,
  kind,
}: {
  ids: string[];
  /** Leave out for tools the new files no longer have. */
  tools?: PluginFolderServer["tools"] | undefined;
  badge: "New" | "Changed" | "Removed";
  kind: string;
}) {
  const names = toolWords(ids);
  return ids.map((id, index) => {
    const declared = tools?.[id]?.kind;
    return (
      <PluginPart
        key={id}
        icon="Plug"
        name={capitalize(names[index]!)}
        badge={badge}
        kind={kind}
      >
        <PluginPartLine icon="Ban">
          {badge === "Removed"
            ? "Agents can’t use it anymore."
            : `${declared ? effect[declared] : "Counts as a change."} Starts blocked.`}
        </PluginPartLine>
      </PluginPart>
    );
  });
}

function ProgramChange({
  kind,
  before,
  after,
}: {
  kind: string;
  before: PluginProgram | null;
  after: PluginProgram | null;
}) {
  const command = pair(before, after, programCommand);
  const folder = pair(before, after, ({ cwd }) => cwd ?? "./");
  return (
    <>
      {command && (
        <Replacement
          icon="Terminal"
          kind={kind}
          name="Command"
          was="It ran"
          now="Now it runs"
          {...command}
        />
      )}
      {folder && (
        <Replacement
          icon="Folder"
          kind={kind}
          name="Working folder"
          was="It ran in"
          now="Now it runs in"
          {...folder}
        />
      )}
    </>
  );
}

function pair(
  before: PluginProgram | null,
  after: PluginProgram | null,
  value: (program: PluginProgram) => string,
) {
  const old = before && value(before);
  const next = after && value(after);
  return old === next ? null : { old, next };
}

function Replacement({
  icon,
  kind,
  name,
  was,
  now,
  old,
  next,
}: {
  icon: DesktopIconName;
  kind: string;
  name: string;
  was: string;
  now: string;
  old: string | null;
  next: string | null;
}) {
  return (
    <PluginPart
      icon={icon}
      name={name}
      badge={!old ? "New" : !next ? "Removed" : "Changed"}
      kind={kind}
    >
      {next !== null && (
        <PluginPartLine icon="ArrowRight">
          {now} <CodeText>{next}</CodeText>
        </PluginPartLine>
      )}
      {old !== null && (
        <PluginPartLine icon="Undo2">
          {was} <CodeText>{old}</CodeText>
        </PluginPartLine>
      )}
    </PluginPart>
  );
}

function Codes({ values }: { values: string[] }): ReactNode {
  return values.map((value, index) => (
    <span key={value}>
      {index > 0 && ", "}
      <CodeText>{value}</CodeText>
    </span>
  ));
}
