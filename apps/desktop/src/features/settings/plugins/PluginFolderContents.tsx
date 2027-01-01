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
import { nameOfId } from "@/features/settings/sources/source-rows";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginLogos,
  PluginProgram,
} from "@/lib/api/plugin-folders";

import { connectorLogo } from "./connector-logos";
import { PluginChanges, type PluginChangeSet } from "./PluginChanges";
import { LogoMark } from "./PluginsPicture";
import {
  CodeText,
  PluginPart,
  PluginPartLine,
  PluginParts,
} from "./PluginParts";
import { pluginByline } from "./plugin-folder-byline";
import {
  capitalize,
  connectorSummary,
  destinations,
  downloadSource,
  itemNames,
  leftOut,
  programWarning,
  serviceName,
  sourceTitle,
  toolGroups,
} from "./plugin-folder-words";
import { programCommand } from "./plugin-program-command";
import "@/features/settings/settings.css";
import "@/features/settings/sources/custom-source.css";
import "./plugins.css";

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

/** The review before a plugin is added, or before new files replace approved ones. */
export function PluginFolderReview({
  folder,
  origin,
  bundle = false,
  changes,
  logos,
}: {
  folder: PluginFolder;
  /** The plugin's images, when it has any. */
  logos?: PluginLogos | undefined;
  /** Where the files are. Left out when only the changes need a review. */
  origin?: string;
  bundle?: boolean | undefined;
  changes?: PluginChangeSet | undefined;
}) {
  const programs = folder.servers.flatMap(({ program }) => program ?? []);
  return (
    <div data-folder-review>
      <div className="plugin-folder-summary">
        <div className="plugin-folder-identity">
          <IconTile>
            <LogoMark
              logo={logos?.plugin}
              size={22}
              fallback={<DesktopIcon name="Package" size={20} />}
            />
          </IconTile>
          <div className="min-w-0 wrap-anywhere">
            <p className="font-medium">{folder.display_name}</p>
            <p className="text-muted-foreground">
              {pluginByline(folder, changes?.previous)}
            </p>
          </div>
        </div>
        {programs.length > 0 ? (
          <PluginProgramWarning
            programs={programs}
            services={folder.servers.length}
            usesKey={folder.servers.some(
              ({ program, sign_in, sign_in_fields }) =>
                program && (sign_in.length > 0 || sign_in_fields.length > 0),
            )}
          />
        ) : (
          <Alert role="note" presentation="callout" data-folder-notice>
            <DesktopIcon name="ShieldCheck" size={16} />
            <AlertDescription>
              {`No code runs on this computer. Agents reach ${folder.display_name}’s own ${folder.servers.length === 1 ? "server" : "servers"} through ticketd.`}
            </AlertDescription>
          </Alert>
        )}
      </div>
      {changes && <PluginChanges folder={folder} logos={logos} {...changes} />}
      {origin !== undefined && (
        <>
          <SettingsSection level={3} title="It brings">
            <PluginParts>
              {folder.servers.map((server) => (
                <ServerParts
                  key={server.name}
                  folder={folder}
                  server={server}
                  logos={logos}
                />
              ))}
            </PluginParts>
          </SettingsSection>
          <LeftOut folder={folder} level={3} />
          <SettingsSection level={3} title="On this computer">
            <SettingsList>
              <Facts
                folder={folder}
                origin={origin}
                bundle={bundle}
                review
                reconnecting={changes?.servers.flatMap(({ name, reconnect }) =>
                  reconnect ? [name] : [],
                )}
              />
            </SettingsList>
          </SettingsSection>
        </>
      )}
    </div>
  );
}

/** What an added plugin brings and runs, on its own page. */
export function PluginFolderContents({
  folder,
  origin,
  bundle = false,
  development = false,
  lastMessage,
  stopped = false,
  componentLinks,
  logos,
  bundleAction,
  allowBundleReplacement = true,
  controls,
}: {
  folder: PluginFolder;
  origin: string;
  bundle?: boolean | undefined;
  /** The program runs from the person’s own folder, not from ticketd’s copy. */
  development?: boolean;
  /** The last line a program printed before ticketd stopped it, by server. */
  lastMessage?:
    ((server: PluginFolderServer) => string | undefined) | undefined;
  stopped?: boolean;
  bundleAction?: ReactNode;
  allowBundleReplacement?: boolean;
  controls?: ReactNode;
  componentLinks?: (server: PluginFolderServer) => PluginComponentLinks;
  logos?: PluginLogos | undefined;
}) {
  return (
    <div className="plugin-folder-contents">
      <SettingsSection title="What it brings">
        <SettingsList>
          {folder.servers.map((server) => (
            <ServerRows
              key={server.name}
              folder={folder}
              server={server}
              stopped={stopped}
              links={componentLinks?.(server)}
              logos={logos}
            />
          ))}
        </SettingsList>
      </SettingsSection>
      <LeftOut folder={folder} level={2} />
      <SettingsSection
        title={
          folder.servers.some(({ program }) => program)
            ? "Program"
            : "On this computer"
        }
      >
        <SettingsList>
          <Facts
            folder={folder}
            origin={origin}
            bundle={bundle}
            development={development}
            lastMessage={lastMessage}
            note={
              allowBundleReplacement &&
              "ticketd uses its own copy. Choose a new bundle to update this plugin."
            }
            action={bundleAction}
          />
          {controls}
        </SettingsList>
      </SettingsSection>
    </div>
  );
}

export function PluginProgramWarning({
  programs,
  services,
  usesKey,
}: {
  programs: PluginProgram[];
  /** How many connectors the plugin brings, when some of them run no program. */
  services?: number;
  /** True once the plugin says its program needs a sign-in. */
  usesKey?: boolean;
}) {
  return (
    <Alert
      tone="attention"
      role="note"
      presentation="callout"
      data-folder-notice
    >
      <DesktopIcon name="TriangleAlert" size={16} />
      <AlertDescription>
        {programWarning(programs, {
          ...(services !== undefined && { services }),
          ...(usesKey !== undefined && { usesKey }),
        })}
      </AlertDescription>
    </Alert>
  );
}

function ServerParts({
  folder,
  server,
  logos,
}: {
  folder: PluginFolder;
  server: PluginFolderServer;
  logos: PluginLogos | undefined;
}) {
  const { reads, asks } = toolGroups(server.tools);
  const undeclared = reads.length + asks.length === 0;
  return (
    <>
      <PluginPart
        icon="Plug"
        mark={
          <LogoMark
            logo={connectorLogo(logos, server.name)}
            fallback={<DesktopIcon name="Plug" size={14} />}
          />
        }
        name={serviceName(folder, server)}
        kind="Connector"
      >
        {undeclared && (
          <PluginPartLine icon="Eye">
            Its tools show up when you connect it
          </PluginPartLine>
        )}
        {reads.length > 0 && (
          <PluginPartLine icon="Eye">
            {capitalize(reads.join(", "))}
          </PluginPartLine>
        )}
        {(undeclared || asks.length > 0) && (
          <PluginPartLine icon="Hand">
            {`Asks first: ${undeclared ? "anything that sends or changes" : asks.join(", ")}`}
          </PluginPartLine>
        )}
      </PluginPart>
      {server.tickets && (
        <PluginPart
          icon="CircleDot"
          name={
            server.tickets.items
              ? sourceTitle(server.tickets)
              : nameOfId(server.tickets.id)
          }
          kind="Ticket source"
        >
          <PluginPartLine icon="Inbox">
            {`New ${itemNames(server.tickets).many} come in as tickets`}
          </PluginPartLine>
        </PluginPart>
      )}
    </>
  );
}

function ServerRows({
  folder,
  server,
  stopped,
  links,
  logos,
}: {
  folder: PluginFolder;
  server: PluginFolderServer;
  stopped: boolean;
  links: PluginComponentLinks | undefined;
  logos: PluginLogos | undefined;
}) {
  const status = stopped && <StatusLabel tone="neutral">Stopped</StatusLabel>;
  const { connector, source } = links ?? {};
  return (
    <>
      <SettingsRow
        className="plugin-component-row"
        title={connector?.name ?? serviceName(folder, server)}
        leading={
          <SettingsRowTile>
            <LogoMark
              logo={connectorLogo(logos, server.name)}
              size={14}
              fallback={<DesktopIcon name="Plug" size={14} />}
            />
          </SettingsRowTile>
        }
        description={connectorSummary(folder, server)}
        trailing={
          connector ? (
            <StatusLabel tone={connector.tone}>{connector.status}</StatusLabel>
          ) : (
            status
          )
        }
        {...(connector && {
          openLabel: `Open ${connector.name}`,
          onOpen: connector.onOpen,
        })}
      />
      {server.tickets && (
        <SettingsRow
          className="plugin-component-row"
          title={
            source?.name ??
            (server.tickets.items
              ? sourceTitle(server.tickets)
              : nameOfId(server.tickets.id))
          }
          leading={
            <SettingsRowTile>
              <DesktopIcon name="CircleDot" size={14} />
            </SettingsRowTile>
          }
          description={["Ticket source.", source?.description]
            .filter(Boolean)
            .join(" ")}
          trailing={
            source ? (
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

function LeftOut({ folder, level }: { folder: PluginFolder; level: 2 | 3 }) {
  if (folder.warnings.length === 0) return null;
  const rows = folder.warnings.map((warning) => leftOut(warning));
  return (
    <SettingsSection level={level} title="Left out">
      <PluginParts>
        {rows.map(({ icon, name, code, kind, reason }, index) => (
          <PluginPart
            key={index}
            icon={icon}
            name={code ? <CodeText>{name}</CodeText> : name}
            kind={kind}
          >
            {reason && <PluginPartLine icon="Ban">{reason}</PluginPartLine>}
          </PluginPart>
        ))}
      </PluginParts>
    </SettingsSection>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

function Facts({
  folder,
  origin,
  bundle,
  development = false,
  review = false,
  reconnecting,
  lastMessage,
  note,
  action,
}: {
  folder: PluginFolder;
  origin: string;
  bundle: boolean;
  development?: boolean;
  review?: boolean;
  /** Servers whose new connection the changes above already show. */
  reconnecting?: string[] | undefined;
  lastMessage?:
    ((server: PluginFolderServer) => string | undefined) | undefined;
  /** What a person can do with an installed bundle. */
  note?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <dl className="cli-details program-facts plugin-folder-facts">
      {folder.servers.map((server) => (
        <ServerFacts
          key={server.name}
          server={server}
          review={review}
          showConnection={!reconnecting?.includes(server.name)}
          suffix={folder.servers.length > 1 ? ` · ${server.name}` : ""}
          development={development}
          lastMessage={lastMessage?.(server)}
        />
      ))}
      <Fact
        label={!bundle ? "Folder" : review ? "Plugin bundle" : "Installed from"}
      >
        <CodeText>{origin}</CodeText>
        {bundle && review && (
          <span>
            ticketd keeps its own copy. You can delete the bundle after
            installation.
          </span>
        )}
        {bundle && !review && note && <span>{note}</span>}
        {action}
      </Fact>
    </dl>
  );
}

function ServerFacts({
  server,
  review,
  showConnection,
  suffix,
  development,
  lastMessage,
}: {
  server: PluginFolderServer;
  review: boolean;
  showConnection: boolean;
  suffix: string;
  development: boolean;
  lastMessage: string | undefined;
}) {
  const { program, sign_in_fields: fields } = server;
  const connects = destinations(server);
  const from = program?.downloads_code && downloadSource(program);
  return (
    <>
      {program && (
        <>
          <Fact label={`Runs${suffix}`}>
            <CodeText>{programCommand(program)}</CodeText>
          </Fact>
          {lastMessage && (
            <Fact label="Last message">
              <CodeText>{lastMessage}</CodeText>
            </Fact>
          )}
          <Fact label="Working folder">
            <span>
              {program.cwd?.startsWith("${PLUGIN_DATA}")
                ? "In the plugin’s data folder"
                : development
                  ? "In the plugin’s own folder"
                  : "In ticketd’s approved copy"}
            </span>
            {program.cwd && <CodeText>{program.cwd}</CodeText>}
          </Fact>
          {program.downloads_code && (
            <Fact label="Downloads">
              <span>
                {from
                  ? `From ${from}, when it starts`
                  : "It may download code when it starts"}
              </span>
            </Fact>
          )}
        </>
      )}
      {showConnection && review && fields.length > 0 && (
        <Fact label={`Sign-in fields${suffix}`}>
          <ul role="list" aria-label={`Sign-in fields for ${server.name}`}>
            {fields.map((field) => (
              <li key={field.key}>
                {field.secret ? `${field.title} · Secret` : field.title}
              </li>
            ))}
          </ul>
        </Fact>
      )}
      {showConnection && connects.length > 0 && (
        <Fact label={`Connects to${suffix}`}>
          <ul role="list">
            {connects.map((host) => (
              <li key={host}>
                <CodeText>{host}</CodeText>
              </li>
            ))}
          </ul>
        </Fact>
      )}
    </>
  );
}
