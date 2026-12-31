import type { ReactNode } from "react";
import { StatusLabel } from "@/components/ui/status-label";
import type { StatusDotTone } from "@/components/ui/status-dot";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconTile } from "@/components/ui/icon-tile";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginIdentity,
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
  bundleAction,
  allowBundleReplacement = true,
  controls,
}: {
  folder: PluginFolder;
  origin: string;
  bundle?: boolean | undefined;
  update?: PluginUpdateReview["changes"] | undefined;
  review?: boolean;
  stopped?: boolean;
  bundleAction?: ReactNode;
  allowBundleReplacement?: boolean;
  controls?: ReactNode;
  componentLinks?: (server: PluginFolderServer) => PluginComponentLinks;
}) {
  const programs = folder.servers.flatMap(({ program }) => program ?? []);
  return (
    <div
      className="plugin-folder-contents"
      data-folder-review={review || undefined}
    >
      {review && (
        <>
          {update ? (
            <div className="grid min-w-0 gap-2 wrap-anywhere">
              <p>
                This bundle replaces the installed plugin{" "}
                <CodeText>{folder.name}</CodeText>.
              </p>
              <dl className="grid min-w-0 gap-2 sm:grid-cols-2">
                {update.previous && (
                  <Identity label="Installed" plugin={update.previous} />
                )}
                <Identity label="New bundle" plugin={folder} />
              </dl>
            </div>
          ) : (
            <PluginReviewIdentity plugin={folder} />
          )}
          {programs.length ? (
            <PluginProgramWarning programs={programs} review />
          ) : (
            <Alert role="note" presentation="callout" data-folder-notice>
              <DesktopIcon name="ShieldCheck" size={16} />
              <AlertDescription>
                No plugin code runs on this computer. Agents reach the service’s
                server through ticketd.
              </AlertDescription>
            </Alert>
          )}
        </>
      )}
      {update && (
        <PluginChanges changes={update} folder={folder} showWarning={false} />
      )}
      <SettingsSection title="What it brings">
        <SettingsList>
          {folder.servers.map((server) => (
            <ServerContents
              key={server.name}
              server={server}
              review={review}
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
              <SettingsRow
                key={index}
                leading={
                  <SettingsRowTile>
                    <DesktopIcon name="Ban" />
                  </SettingsRowTile>
                }
                title={warning}
              />
            ))}
          </SettingsList>
        </SettingsSection>
      )}
      <SettingsSection
        title={!review && programs.length > 0 ? "Program" : "On this computer"}
      >
        <SettingsList>
          <dl className="plugin-folder-facts">
            {folder.servers.map((server) => (
              <ServerFacts
                key={server.name}
                server={server}
                review={review}
                labelServer={folder.servers.length > 1}
                showConnection={
                  !update?.servers.some(
                    (change) => change.name === server.name && change.reconnect,
                  )
                }
              />
            ))}
            <PluginFact
              label={
                bundle
                  ? review
                    ? "Plugin bundle"
                    : "Installed from"
                  : "Source folder"
              }
            >
              <div className="grid gap-1">
                <CodeText>{origin}</CodeText>
                {bundle && (review || allowBundleReplacement) && (
                  <span>
                    {review
                      ? "ticketd keeps its own copy. You can delete the bundle after installation."
                      : "ticketd uses its own copy. Choose a new bundle to update this plugin."}
                  </span>
                )}
                {bundleAction && <div className="mt-1">{bundleAction}</div>}
              </div>
            </PluginFact>
          </dl>
          {controls}
        </SettingsList>
      </SettingsSection>
    </div>
  );
}

function PluginReviewIdentity({ plugin }: { plugin: PluginIdentity }) {
  return (
    <div className="plugin-folder-identity">
      <IconTile>
        <DesktopIcon name="Plug" size={20} />
      </IconTile>
      <div className="min-w-0 wrap-anywhere">
        <p className="font-medium">{plugin.display_name}</p>
        <p className="text-muted-foreground">{pluginByline(plugin)}</p>
      </div>
    </div>
  );
}

function PluginFact({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="plugin-folder-fact">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 wrap-anywhere">{children}</dd>
    </div>
  );
}

function Identity({
  label,
  plugin,
}: {
  label: string;
  plugin: PluginIdentity;
}) {
  return (
    <div className="grid min-w-0 content-start gap-1">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="grid">
        <span className="font-medium">{plugin.display_name}</span>
        <span className="text-muted-foreground">{pluginByline(plugin)}</span>
      </dd>
    </div>
  );
}

export function PluginProgramWarning({
  programs,
  review = false,
}: {
  programs: PluginProgram[];
  review?: boolean;
}) {
  return (
    <Alert
      tone="attention"
      role="note"
      {...(review && {
        presentation: "callout",
        "data-folder-notice": true,
      })}
    >
      {review && <DesktopIcon name="TriangleAlert" size={16} />}
      <AlertDescription>
        This plugin runs a program on this computer as you, with access to your
        files and the network. If this program uses a key, an agent that runs
        commands could read it.
        {programs.some((program) => program.downloads_code) &&
          " A command may download code when it starts, so ticketd can’t show you what will run."}
      </AlertDescription>
    </Alert>
  );
}

function ServerContents({
  server,
  review,
  stopped,
  links,
}: {
  server: PluginFolderServer;
  review: boolean;
  stopped: boolean;
  links: PluginComponentLinks | undefined;
}) {
  const tools = Object.entries(server.tools);
  const status = stopped && <StatusLabel tone="neutral">Stopped</StatusLabel>;
  const { connector, source } = links ?? {};
  return (
    <>
      <SettingsRow
        className="plugin-component-row"
        variant={review ? "top" : "center"}
        title={connector?.name ?? server.name}
        leading={
          <SettingsRowTile>
            <DesktopIcon name="Plug" />
          </SettingsRowTile>
        }
        trailing={
          review ? (
            <span className="text-muted-foreground">Connector</span>
          ) : connector ? (
            <StatusLabel tone={connector.tone}>{connector.status}</StatusLabel>
          ) : (
            status
          )
        }
        {...(connector && {
          openLabel: `Open ${connector.name}`,
          onOpen: connector.onOpen,
        })}
        description={
          <div className="grid gap-1">
            {!review && <span>Connector</span>}
            {tools.length === 0 ? (
              <span>The connector provides its own list of tools.</span>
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
          className="plugin-component-row"
          variant={review ? "top" : "center"}
          title={source?.name ?? server.tickets.place}
          leading={
            <SettingsRowTile>
              <DesktopIcon name="CircleDot" />
            </SettingsRowTile>
          }
          description={
            review
              ? "New tickets come from this source."
              : source?.description
                ? `Ticket source · ${source.description}`
                : "Ticket source"
          }
          trailing={
            review ? (
              <span className="text-muted-foreground">Ticket source</span>
            ) : source ? (
              <StatusLabel tone={source.tone}>{source.status}</StatusLabel>
            ) : (
              status
            )
          }
          {...(source && {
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
  labelServer,
  showConnection,
}: {
  server: PluginFolderServer;
  review: boolean;
  labelServer: boolean;
  showConnection: boolean;
}) {
  const { address, hosts, program } = server;
  const destinations = [address, ...hosts].filter((host): host is string =>
    Boolean(host),
  );
  const suffix = labelServer ? ` · ${server.name}` : "";
  return (
    <>
      {program && (
        <>
          <PluginFact label={`Runs${suffix}`}>
            <CodeText>{programCommand(program)}</CodeText>
          </PluginFact>
          <PluginFact label="Working folder">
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
          </PluginFact>
          {program.downloads_code && (
            <PluginFact label="Downloads">
              May download code when it starts.
            </PluginFact>
          )}
        </>
      )}
      {showConnection && review && server.sign_in_fields.length > 0 && (
        <PluginFact label={`Sign-in fields${suffix}`}>
          <SignInFields server={server} />
        </PluginFact>
      )}
      {showConnection && destinations.length > 0 && (
        <PluginFact label={`Connects to${suffix}`}>
          <ul role="list" className="m-0 grid list-none gap-1 p-0">
            {destinations.map((host) => (
              <li key={host}>
                <CodeText>{host}</CodeText>
              </li>
            ))}
          </ul>
        </PluginFact>
      )}
    </>
  );
}

function SignInFields({ server }: { server: PluginFolderServer }) {
  return (
    <ul
      role="list"
      aria-label={`Sign-in fields for ${server.name}`}
      className="m-0 grid list-none gap-1 p-0 wrap-anywhere"
    >
      {server.sign_in_fields.map((field) => (
        <li key={field.key}>
          {field.title}
          {field.secret && " · Secret"}
        </li>
      ))}
    </ul>
  );
}

function CodeText({ children }: { children: string }) {
  return (
    <code className="wrap-anywhere whitespace-pre-wrap font-mono">
      {children}
    </code>
  );
}

export function PluginChanges({
  changes,
  folder,
  installedFolder,
  showWarning = true,
}: {
  changes: PluginUpdateReview["changes"];
  folder: PluginFolder;
  installedFolder?: PluginFolder;
  showWarning?: boolean;
}) {
  const { changed_files: changed, servers } = changes;
  const programs = servers.flatMap(({ command }) => command?.after ?? []);
  return (
    <div className="plugin-folder-contents" data-folder-review>
      {installedFolder && <PluginReviewIdentity plugin={folder} />}
      {showWarning && programs.length > 0 && (
        <PluginProgramWarning programs={programs} review />
      )}
      <SettingsSection title="What changed">
        <SettingsList>
          {servers.map((server) => {
            const added =
              installedFolder &&
              !installedFolder.servers.some(
                (entry) => entry.name === server.name,
              );
            const candidate =
              (server.reconnect || added) &&
              folder.servers.find((entry) => entry.name === server.name);
            return (
              <SettingsRow
                key={server.name}
                leading={
                  <SettingsRowTile>
                    <DesktopIcon name="Plug" />
                  </SettingsRowTile>
                }
                variant="top"
                title={
                  candidate && folder.servers.length === 1
                    ? folder.display_name
                    : server.name
                }
                description={
                  <div className="grid gap-1">
                    {server.reconnect && (
                      <StatusLabel tone="attention">
                        Reconnect after approval
                      </StatusLabel>
                    )}
                    {candidate && (
                      <>
                        <NamedChanges
                          label="Destination after approval"
                          values={
                            candidate.address
                              ? [candidate.address, ...candidate.hosts]
                              : candidate.hosts
                          }
                        />
                        {candidate.sign_in_fields.length > 0 ? (
                          <div>
                            <span>Sign-in fields</span>
                            <SignInFields server={candidate} />
                          </div>
                        ) : (
                          <span>No sign-in fields</span>
                        )}
                      </>
                    )}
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
                    {!added && (
                      <NamedChanges
                        label="New hosts"
                        values={server.added_hosts}
                      />
                    )}
                    <NamedChanges
                      label="Removed hosts"
                      values={server.removed_hosts}
                    />
                    {server.command && <ProgramChanges {...server.command} />}
                  </div>
                }
              />
            );
          })}
          <SettingsRow
            leading={
              <SettingsRowTile>
                <DesktopIcon name="FileText" />
              </SettingsRowTile>
            }
            title={`${changed} ${changed === 1 ? "file" : "files"} changed`}
          />
        </SettingsList>
      </SettingsSection>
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
            <CodeText>{value}</CodeText>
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
