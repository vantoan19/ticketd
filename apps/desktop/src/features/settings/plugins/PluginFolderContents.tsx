import { StatusLabel } from "@/components/ui/status-label";
import { Alert, AlertDescription } from "@/components/ui/alert";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginProgram,
} from "@/lib/api/plugin-folders";

import { pluginByline } from "./plugin-folder-byline";

export function PluginFolderContents({
  folder,
  origin,
  review = false,
  stopped = false,
}: {
  folder: PluginFolder;
  origin: string;
  review?: boolean;
  stopped?: boolean;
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
      <SettingsSection title="What it brings">
        <SettingsList>
          {folder.servers.map((server) => (
            <ServerContents
              key={server.name}
              server={server}
              stopped={stopped}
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
            title="Source folder"
            description={<CodeText>{origin}</CodeText>}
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
}: {
  server: PluginFolderServer;
  stopped: boolean;
}) {
  const tools = Object.entries(server.tools);
  const status = stopped && <StatusLabel tone="neutral">Stopped</StatusLabel>;
  return (
    <>
      <SettingsRow
        title={server.name}
        trailing={status}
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
          title={server.tickets.place}
          description="Ticket source"
          trailing={status}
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

export function programCommand(program: PluginProgram) {
  return [program.command, ...program.args]
    .map((argument) => JSON.stringify(argument))
    .join(" ");
}

function CodeText({ children }: { children: string }) {
  return (
    <code className="break-all whitespace-pre-wrap font-mono">{children}</code>
  );
}
