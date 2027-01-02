/** Icon-free Settings route definitions and resolution helpers. */
export const SETTINGS_SECTION_IDS = [
  "setup",
  "appearance",
  "today",
  "attention",
  "terminal",
  "browser",
  "quick-capture",
  "workspace-sync",
  "files",
  "backups-export",
  "tags",
  "ticket-types",
  "workflow",
  "templates",
  "command-line",
  "agent-skills",
  "agents",
  "instructions",
  "automations",
  "ticket-sources",
  "plugins",
  "source-control",
  "keyboard-shortcuts",
  "diagnostics",
  "about",
] as const;

export type SettingsSectionId = (typeof SETTINGS_SECTION_IDS)[number];

/** What decides which page Settings opens on. */
export interface SettingsOpening {
  /** Set up ticketd is neither finished nor hidden. */
  setupPending: boolean;
  /** The first page with a problem the person has to fix (`pageNeedingYou`), if any. */
  needs?: SettingsSectionId | null;
  /** The page the person last used, as stored: an old name, or one that no longer exists, is tolerated. */
  last?: string | null;
  /** False on Linux where the embedded Browser setting is hidden. */
  browserSupported?: boolean;
}

/** Whether a section is available on this platform. */
export function isSettingsSectionAvailable(
  id: SettingsSectionId,
  options?: { browserSupported?: boolean },
): boolean {
  return id !== "browser" || options?.browserSupported !== false;
}

/**
 * The page Settings opens on, in this order: the page that needs the person,
 * else Set up ticketd while it is unfinished, else the page last visited, else
 * Appearance. This is the one place the rule lives.
 */
export function initialSettingsPage(opening: SettingsOpening): SettingsPageId {
  const availability =
    opening.browserSupported === undefined
      ? undefined
      : { browserSupported: opening.browserSupported };
  if (opening.needs && isSettingsSectionAvailable(opening.needs, availability))
    return opening.needs;
  if (opening.setupPending) return "setup";
  const last = opening.last
    ? resolveSettingsPage(opening.last, availability)
    : null;
  // Set up ticketd has left the sidebar by now; Search and a thing opened in place are not pages to come back to.
  if (last && navSectionOf(last) === last && last !== "setup") return last;
  return "appearance";
}

/** The id of the search field in the nav, which ⌘F and Ctrl+F focus. */
export const SEARCH_INPUT_ID = "settings-search-input";

/**
 * A page Settings can open: a section, Search, a connection opened in place
 * (`source-<connection id>`, shown under Ticket sources) or an agent opened in
 * place (`agent:<harness id>`, shown under Agents). The agent prefix has a colon
 * because no section id has one: `agent-skills` is a section of its own.
 */
export type SettingsPageId =
  | SettingsSectionId
  | "search"
  | "plugin-linear"
  | `source-${string}`
  | `agent:${string}`;

/** The page id of an agent opened in place. */
export function agentPageId(harnessId: string): SettingsPageId {
  return `agent:${harnessId}`;
}

/**
 * Page names that earlier versions used, in saved state, links and code that
 * has not caught up. Each lands on the page that took its content.
 */
const LEGACY_PAGES = {
  attachments: "files",
  "google-drive": "files",
  location: "backups-export",
  backups: "backups-export",
  export: "backups-export",
  chat: "agents",
  sources: "ticket-sources",
} as const satisfies Record<string, SettingsSectionId>;

export type LegacySettingsPageId = keyof typeof LEGACY_PAGES;

/** The current page for an id that may be an old name; an unknown or unavailable id opens Appearance. */
export function resolveSettingsPage(
  page: string,
  options?: { browserSupported?: boolean },
): SettingsPageId {
  if (Object.hasOwn(LEGACY_PAGES, page))
    return LEGACY_PAGES[page as LegacySettingsPageId];
  if (
    page === "search" ||
    page === "plugin-linear" ||
    page.startsWith("source-") ||
    page.startsWith("agent:")
  )
    return page as SettingsPageId;
  const matched = SETTINGS_SECTION_IDS.find((id) => id === page);
  if (matched && isSettingsSectionAvailable(matched, options)) return matched;
  return "appearance";
}

/** The sidebar entry a page belongs to: a connection opens under Ticket sources, an agent under Agents, Search under none. */
export function navSectionOf(page: SettingsPageId): SettingsSectionId | null {
  if (page === "search") return null;
  if (page === "plugin-linear") return "plugins";
  if (page !== "source-control" && page.startsWith("source-"))
    return "ticket-sources";
  if (page.startsWith("agent:")) return "agents";
  return page as SettingsSectionId;
}

/** The DOM id of a card on a Settings page. */
export function settingsCardId(id: string) {
  return `settings-${id}`;
}
