import type { FailureCode } from "@/lib/api/bridge-failure";
import type { GithubIntegration } from "@/lib/api/github";
import { githubRepositoryHost, lastGithubRefresh } from "./github-repositories";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import type { SavedSource, SourceEntry, SourceStatus } from "@/lib/api/sources";
import { relativeDateTime } from "@/lib/format";
import {
  capitalize,
  itemNames,
  sourceTitle,
} from "@/features/settings/plugins/plugin-folder-words";

/** The core says these when the account itself is the problem. */
export const SIGNED_OUT: readonly string[] = [
  "unauthenticated",
  "not_signed_in",
  "forbidden",
];

/** Codes where the extension host switched off a connection until Retry. */
export const EXTENSION_LATCHED: readonly FailureCode[] = [
  "extension_crash_limit",
  "extension_timeout_limit",
];

export function isExtensionLatched(code?: string): boolean {
  return (
    code !== undefined &&
    (EXTENSION_LATCHED as readonly string[]).includes(code)
  );
}

export type SourceRowStatus =
  "Connected" | "Not connected" | "Needs sign-in" | "Unavailable" | "Stopped";

export type SourceRow = {
  /** The Settings page id (`source-<id>` or `source-provider:<provider>`). */
  id: SettingsPageId;
  name: string;
  /** "Built in" or "Custom". */
  origin: string;
  development: boolean;
  status: SourceRowStatus;
  signsInWith: string;
  /** What arrives ("3 repositories"), or null before anything is connected. */
  bringsIn: string | null;
  /** "Refreshed 4 min ago", when the source has something to refresh. */
  refreshed: string | null;
  entry: SourceEntry | null;
};

const BUILT_IN = new Set(["github", "linear"]);

/** "example-tracker" reads "Example tracker": the program's ID is all that is known before it runs. */
export function nameOfId(id: string): string {
  return capitalize(id.replace(/-/g, " "));
}

/** What a source calls its items. `place` is the container, never the noun. */
export function sourceItems(source: SourceEntry["source"]) {
  return itemNames({ items: source.presentation?.item_name ?? undefined });
}

/** The plugin's own word for its items opens the row of a source nobody renamed. */
export function sourceName({ saved, source }: SourceEntry) {
  const items = source.presentation?.item_name;
  return items && (!saved || saved.name === source.name)
    ? sourceTitle({ items })
    : (saved?.name ?? source.name);
}

export function withArticle(phrase: string): string {
  return `${/^[aeiou]/i.test(phrase) ? "An" : "A"} ${phrase}`;
}

/** GitHub signs in through the person's `gh` login, as long as its source asks for no secret of its own. */
export function signsInWithGh(entry: SourceEntry): boolean {
  const { provider, schema } = entry.source;
  return (
    provider === "github" &&
    !schema.fields.some(({ type }) => type === "secret")
  );
}

/** Who the source signs in as, in the person's words, from what the source declares. */
export function signsInWith(entry: SourceEntry): string {
  const { schema } = entry.source;
  if (signsInWithGh(entry)) return "Your gh login";
  const secret = schema.fields.find((field) => field.type === "secret");
  if (!secret) return "No sign-in";
  const label = secret.label.trim();
  // "Personal API key" reads "An API key"; a label with no key or token stays as it is.
  const kind = label.match(/\b(API )?(key|token)\b/i);
  const phrase = kind
    ? `${kind[1] ? "API " : ""}${kind[2]!.toLowerCase()}`
    : label.charAt(0).toLowerCase() + label.slice(1);
  return withArticle(phrase);
}

export function plural(noun: string, count: number): string {
  if (count === 1) return noun;
  return /[^aeiou]y$/.test(noun) ? `${noun.slice(0, -1)}ies` : `${noun}s`;
}

/** What the saved configuration brings in, counted in the source's own noun. */
function bringsIn(entry: SourceEntry): string | null {
  const target = entry.source.presentation?.target;
  const config = entry.saved?.config;
  if (!target || !config) return null;
  const value = config[target.field];
  const count = Array.isArray(value)
    ? value.length
    : typeof value === "string" && value.trim()
      ? 1
      : 0;
  if (count === 0) return null;
  return `${count} ${plural(target.label.toLowerCase(), count)}`;
}

function statusOf(
  entry: SourceEntry,
  health: SourceStatus | undefined,
): SourceRowStatus {
  if (entry.unavailable) return "Unavailable";
  if (!entry.saved) return "Not connected";
  if (health?.error && SIGNED_OUT.includes(health.error.code))
    return "Needs sign-in";
  return "Connected";
}

/** Local writes return saved settings without their new connection revision. */
export function afterSourceWrite(
  entry: SourceEntry,
  saved: SavedSource,
): SourceEntry {
  return { ...entry, saved, connection_revision: undefined };
}

/** The Settings page id for a saved connection (`source-<id>`). */
export function sourceConnectionPageId(id: string): SettingsPageId {
  return `source-${id}`;
}

/**
 * The Settings page id for an unsaved provider (`source-github` or
 * `source-provider:<provider>`), avoiding collisions with saved connection ids.
 */
export function sourceProviderPageId(provider: string): SettingsPageId {
  return provider === "github"
    ? "source-github"
    : `source-provider:${provider}`;
}

/**
 * The `SourceActivity.openSettings` target for an unsaved provider: `"github"`
 * for GitHub and `source-provider:<provider>` for all other providers.
 */
export function unsavedSourceSettingsTarget(provider: string): string {
  return provider === "github" ? "github" : sourceProviderPageId(provider);
}

/**
 * Resolves a `SourceActivity.openSettings` target into its Settings page id.
 * Unsaved non-GitHub providers use the `source-provider:` prefix (which can
 * never collide with a connection id); everything else is a saved connection id
 * (including ids that happen to start with `source-`).
 */
export function sourceSettingsPageId(target: string): SettingsPageId {
  return target.startsWith("source-provider:")
    ? (target as SettingsPageId)
    : sourceConnectionPageId(target);
}

/**
 * The Settings page id for a catalog entry. Saved connections use their
 * connection id; unsaved non-GitHub providers use a `provider:` prefix so a
 * provider ID can never collide with another provider's saved connection id.
 */
export function sourcePageId(
  entry: Pick<SourceEntry, "source" | "saved">,
): SettingsPageId {
  if (entry.source.provider !== "github" && entry.saved) {
    return sourceConnectionPageId(entry.saved.id ?? entry.source.provider);
  }
  return sourceProviderPageId(entry.source.provider);
}

export function githubSourceRow(
  integration: GithubIntegration | null,
  now: number,
): SourceRow {
  const repositories = integration?.repositories ?? [];
  const hosts = integration?.hosts ?? [];
  const repoHosts = new Set(
    repositories.map((row) => githubRepositoryHost(row.repository)),
  );
  const relevant = hosts.filter(({ host }) =>
    repoHosts.has(host.toLowerCase()),
  );
  const logins = [
    ...new Set(hosts.flatMap(({ login }) => (login ? [login] : []))),
  ];
  let status: SourceRowStatus = "Not connected";
  if (relevant.some(({ state }) => state === "not_signed_in"))
    status = "Needs sign-in";
  else if (
    relevant.some(
      ({ state }) => state === "unavailable" || state === "not_installed",
    )
  )
    status = "Unavailable";
  else if (
    relevant.some(({ state }) => state === "connected") ||
    (repositories.length > 0 && hosts.length === 0)
  )
    status = "Connected";
  const latest = lastGithubRefresh(repositories);
  return {
    id: "source-github",
    name: "GitHub",
    origin: "Built in",
    development: false,
    status,
    signsInWith: (!repositories.length && logins.join(", ")) || "Your gh login",
    bringsIn: repositories.length
      ? `${repositories.length} ${plural("repository", repositories.length)}`
      : null,
    refreshed: latest
      ? `Refreshed ${relativeDateTime(latest, now)}`
      : "Not refreshed yet",
    entry: null,
  };
}

/** GitHub has one integration. Other sources show each saved connection. */
export function sourceRows(
  entries: readonly SourceEntry[],
  health: readonly SourceStatus[],
  github: GithubIntegration | null,
  now = Date.now(),
  pausedProgramConnections: readonly string[] = [],
): SourceRow[] {
  const rows: SourceRow[] = entries
    .filter(({ source }) => source.provider !== "github")
    .map((entry) => {
      const { saved, source } = entry;
      const status = health.find((item) =>
        saved?.id
          ? item.connection_id === saved.id
          : item.provider === source.provider && !item.connection_id,
      );
      const brings = saved ? bringsIn(entry) : null;
      return {
        id: sourcePageId(entry),
        name: sourceName(entry),
        origin: entry.plugin_name
          ? `From ${entry.plugin_name}`
          : BUILT_IN.has(source.provider)
            ? "Built in"
            : "Custom",
        development: entry.development === true,
        status:
          !entry.unavailable &&
          saved?.id &&
          pausedProgramConnections.includes(saved.id)
            ? "Stopped"
            : statusOf(entry, status),
        signsInWith: signsInWith(entry),
        bringsIn: brings,
        refreshed:
          saved && !entry.unavailable
            ? status?.last_refreshed_at
              ? `Refreshed ${relativeDateTime(status.last_refreshed_at, now)}`
              : "Not refreshed yet"
            : null,
        entry,
      };
    });
  if (github || entries.some(({ source }) => source.provider === "github"))
    rows.unshift(githubSourceRow(github, now));
  return rows;
}
