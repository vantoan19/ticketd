import { StatusLabel } from "@/components/ui/status-label";
import type { StatusDotTone } from "@/components/ui/status-dot";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginProgram,
  PluginUpdateReview,
} from "@/lib/api/plugin-folders";

import { pluginByline } from "./plugin-folder-byline";
import { programCommand } from "./plugin-program-command";

type ComponentLink = {
  name: string;
  description?: string;
  status: string;
  tone: StatusDotTone;
  onOpen: (button: HTMLButtonElement | null) => void;
};

export type PluginComponentLinks = {
  connector?: ComponentLink;
  source?: ComponentLink;
};

export function PluginFolderContents({
  folder,
  origin,
  bundle,
  update,
  review = false,
  stopped = false,
  componentLinks,
}: {
  folder: PluginFolder;
  origin: string;
  bundle?: boolean | undefined;
  update?: PluginUpdateReview["changes"] | undefined;
  review?: boolean;
  stopped?: boolean;
  componentLinks?: (server: PluginFolderServer) => PluginComponentLinks;
}) {
  const programs = folder.servers.flatMap(({ program }) => program ?? []);
  return (
    <div
      className="grid min-w-0 gap-4"
      data-folder-review={review || undefined}
    >
      {review && (
        <>
          <p className="text-sm text-muted-foreground">
            {pluginByline(folder)}
          </p>
          {programs.length ? (
            <PluginProgramWarning programs={programs} />
          ) : (
            <Alert presentation="callout" role="note">
              <AlertDescription>
                No plugin code runs on this computer. Agents reach the service’s
                server through ticketd.
              </AlertDescription>
            </Alert>
          )}
        </>
      )}
      {update && (
        <SettingsSection title="What changed">
          <PluginChanges changes={update} showWarning={false} />
        </SettingsSection>
      )}
      <SettingsSection title="What it brings">
        <SettingsList>
          {folder.servers.map((server) => (
            <ServerContents
              key={server.name}
              server={server}
              stopped={stopped}
              links={componentLinks?.(server)}
            />
          ))}
        </SettingsList>
      </SettingsSection>
      {folder.warnings.length > 0 && (
        <SettingsSection title="Left out">
          <SettingsList>
            {folder.warnings.map((warning, index) => (
              <SettingsRow key={index} title={warning} />
            ))}
          </SettingsList>
        </SettingsSection>
      )}
      <SettingsSection title="On this computer">
        <SettingsList>
          {folder.servers.map((server) => (
            <ServerFacts key={server.name} server={server} review={review} />
          ))}
          <SettingsRow
            title={
              bundle
                ? review
                  ? "Plugin bundle"
                  : "Installed from"
                : "Source folder"
            }
            description={
              <div className="grid gap-1">
                <CodeText>{origin}</CodeText>
                {bundle && (
                  <span>
                    {review
                      ? "ticketd keeps its own copy. You can delete the bundle after installation."
                      : "ticketd uses its own copy. Choose a new bundle to update this plugin."}
                  </span>
                )}
              </div>
            }
          />
        </SettingsList>
      </SettingsSection>
    </div>
  );
}

export function PluginProgramWarning({
  programs,
}: {
  programs: PluginProgram[];
}) {
  return (
    <Alert presentation="callout" tone="attention" role="note">
      <AlertDescription>
        This plugin runs a program on this computer as you, with access to your
        files and the network. If this program uses a key, an agent that runs
        commands could read it.
        {programs.some((program) => program.downloads_code) &&
          " A command downloads code when it starts, so ticketd can’t show you what will run."}
      </AlertDescription>
    </Alert>
  );
}

function ServerContents({
  server,
  stopped,
  links,
}: {
  server: PluginFolderServer;
  stopped: boolean;
  links: PluginComponentLinks | undefined;
}) {
  const tools = Object.entries(server.tools);
  const status = stopped && <StatusLabel tone="neutral">Stopped</StatusLabel>;
  const { connector, source } = links ?? {};
  return (
    <>
      <SettingsRow
        title={connector?.name ?? server.name}
        trailing={
          connector ? (
            <StatusLabel tone={connector.tone}>{connector.status}</StatusLabel>
          ) : (
            status
          )
        }
        {...(connector && {
          leading: (
            <SettingsRowTile>
              <DesktopIcon name="Plug" />
            </SettingsRowTile>
          ),
          openLabel: `Open ${connector.name}`,
          onOpen: connector.onOpen,
        })}
        description={
          <div className="grid gap-1">
            <span>Connector</span>
            {tools.length === 0 ? (
              <span>Its tools show up when you connect it.</span>
            ) : (
              <ul
                role="list"
                aria-label={`Declared tools for ${server.name}`}
                className="m-0 grid list-none gap-1 p-0"
              >
                {tools.map(([name, tool]) => (
                  <li key={name}>
                    <CodeText>{name}</CodeText>
                    {tool.kind &&
                      ` · ${{ read: "Read", send: "Send", change: "Change", delete: "Delete" }[tool.kind]}`}
                  </li>
                ))}
              </ul>
            )}
          </div>
        }
      />
      {server.tickets && (
        <SettingsRow
          title={source?.name ?? server.tickets.place}
          description={
            source?.description
              ? `Ticket source · ${source.description}`
              : "Ticket source"
          }
          trailing={
            source ? (
              <StatusLabel tone={source.tone}>{source.status}</StatusLabel>
            ) : (
              status
            )
          }
          {...(source && {
            leading: (
              <SettingsRowTile>
                <DesktopIcon name="CircleDot" />
              </SettingsRowTile>
            ),
            openLabel: `Open ${source.name} in Ticket sources`,
            onOpen: source.onOpen,
          })}
        />
      )}
    </>
  );
}

function ServerFacts({
  server,
  review,
}: {
  server: PluginFolderServer;
  review: boolean;
}) {
  const { address, hosts, program } = server;
  const destinations = [address, ...hosts].filter((host): host is string =>
    Boolean(host),
  );
  return (
    <>
      {program && (
        <>
          <SettingsRow
            title={`Runs · ${server.name}`}
            description={<CodeText>{programCommand(program)}</CodeText>}
          />
          <SettingsRow
            title="Working folder"
            description={
              <div className="grid gap-1">
                {review && (
                  <span>
                    {program.cwd?.startsWith("${PLUGIN_DATA}")
                      ? "In the plugin’s data folder"
                      : "In ticketd’s approved copy"}
                  </span>
                )}
                <CodeText>{program.cwd ?? "./"}</CodeText>
              </div>
            }
          />
          {program.downloads_code && (
            <SettingsRow
              title="Downloads"
              description="Downloads code when it starts."
            />
          )}
        </>
      )}
      {destinations.length > 0 && (
        <SettingsRow
          title={`Connects to · ${server.name}`}
          description={
            <ul role="list" className="m-0 grid list-none gap-1 p-0">
              {destinations.map((host) => (
                <li key={host}>
                  <CodeText>{host}</CodeText>
                </li>
              ))}
            </ul>
          }
        />
      )}
    </>
  );
}

function CodeText({ children }: { children: string }) {
  return (
    <code className="break-all whitespace-pre-wrap font-mono">{children}</code>
  );
}

export function PluginChanges({
  changes,
  showWarning = true,
}: {
  changes: PluginUpdateReview["changes"];
  showWarning?: boolean;
}) {
  const { changed_files: changed, servers } = changes;
  const programs = servers.flatMap(({ command }) => command?.after ?? []);
  return (
    <div className="grid min-w-0 gap-4" data-folder-review>
      {showWarning && programs.length > 0 && (
        <PluginProgramWarning programs={programs} />
      )}
      <SettingsList>
        {servers.map((server) => (
          <SettingsRow
            key={server.name}
            title={server.name}
            description={
              <div className="grid gap-1">
                <NamedChanges
                  label="New tools · Blocked"
                  values={server.new_tools}
                />
                <NamedChanges
                  label="Changed tools · Blocked"
                  values={server.changed_tools}
                />
                <NamedChanges
                  label="Removed tools"
                  values={server.removed_tools}
                />
                <NamedChanges label="New hosts" values={server.added_hosts} />
                <NamedChanges
                  label="Removed hosts"
                  values={server.removed_hosts}
                />
                {server.command && <ProgramChanges {...server.command} />}
              </div>
            }
          />
        ))}
        <SettingsRow
          title={`${changed} ${changed === 1 ? "file" : "files"} changed`}
        />
      </SettingsList>
    </div>
  );
}

function NamedChanges({ label, values }: { label: string; values: string[] }) {
  if (!values.length) return null;
  return (
    <div>
      <span>{label}</span>
      <ul role="list" className="m-0 list-none p-0">
        {values.map((value) => (
          <li key={value}>
            <code className="break-all whitespace-pre-wrap font-mono">
              {value}
            </code>
          </li>
        ))}
      </ul>
    </div>
  );
}

function ProgramChanges({
  before,
  after,
}: {
  before: PluginProgram | null;
  after: PluginProgram | null;
}) {
  const previousCommand = before && programCommand(before);
  const nextCommand = after && programCommand(after);
  const previousFolder = before && (before.cwd ?? "./");
  const nextFolder = after && (after.cwd ?? "./");
  return (
    <>
      {previousCommand !== nextCommand && (
        <>
          <NamedChanges
            label="Previous command"
            values={previousCommand ? [previousCommand] : []}
          />
          <NamedChanges
            label="New command"
            values={nextCommand ? [nextCommand] : []}
          />
        </>
      )}
      {previousFolder !== nextFolder && (
        <>
          <NamedChanges
            label="Previous working folder"
            values={previousFolder ? [previousFolder] : []}
          />
          <NamedChanges
            label="New working folder"
            values={nextFolder ? [nextFolder] : []}
          />
        </>
      )}
    </>
  );
}
