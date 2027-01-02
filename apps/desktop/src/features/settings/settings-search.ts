import { isWindowsPlatform } from "@/lib/platform";
import { SCOPE_CAPTIONS } from "@/lib/shortcuts-catalog";
import { BUY_ME_A_COFFEE_URL } from "@/lib/support-links";
import {
  SETTINGS_SECTIONS,
  WORKTREES_CAPTION,
  navSectionOf,
  sectionMeta,
  type SettingsPageId,
  type SettingsSectionId,
} from "@/features/settings/settings-sections";

/** One setting row, as Search finds it. */
export interface SettingsEntry {
  title: string;
  description: string;
  /** Related words people might type instead of the title. */
  keywords?: string;
  /** The page that holds the setting. */
  section: SettingsPageId;
  /** Shown only on macOS. */
  macOnly?: boolean;
  /** Shown only when Workspace sync is connected (on the connected rail or its options). */
  syncConnectedOnly?: boolean;
}

/**
 * Every setting row on the pages with a fixed place in `SETTINGS_SECTIONS`,
 * described by the title and description its page shows. Add an entry when a
 * page gains a row; `settings-search.test.ts` keeps each one pointing at a
 * real section and `settings-copy.test.tsx` mounts the pages to check that the
 * title and description are still on them, word for word. Sources add theirs
 * through `sourceEntries`.
 */
export const SETTINGS_ENTRIES: readonly SettingsEntry[] = [
  {
    title: "Set up ticketd",
    description:
      "Finish the few things that make ticketd useful with your agents.",
    keywords:
      "set up setup checklist onboarding getting started first run steps agents hide",
    section: "setup",
  },
  {
    title: "Theme",
    description: "System follows your operating system",
    keywords: "dark mode light colour color appearance system",
    section: "appearance",
  },
  {
    title: "Open tickets",
    description: "Applies the next time you open a ticket from a list.",
    keywords: "split layout expanded view beside the list full width pane",
    section: "appearance",
  },
  {
    title: "Open ticketd on",
    description: "The page you see first.",
    keywords: "today launch startup default all tickets",
    section: "today",
  },
  {
    title: "Who helps you plan",
    description: "Any Agent you made, or a Chat app on its own.",
    keywords: "today planning helper",
    section: "today",
  },
  {
    title: "Suggest to-dos every weekday",
    description:
      "At this time, or when you open ticketd after it. Uses some of your plan’s limit each day.",
    keywords: "today schedule automatic suggestions",
    section: "today",
  },
  {
    title: "Offer suggestions on Today",
    description:
      "Shows the line with Get suggestions. You can write to your agent either way.",
    keywords: "hide planning suggestions",
    section: "today",
  },
  {
    title: "Follow tickets I create",
    description:
      "Their updates reach your Inbox. Reviews arrive for every ticket.",
    keywords: "follow following inbox",
    section: "attention",
  },
  {
    title: "System notifications",
    description:
      "Due reminders, and Chats that need you, while ticketd is open.",
    keywords:
      "notification notifications reminder alert permission allow blocked system settings",
    section: "attention",
  },
  {
    title: "Chat notifications",
    description:
      "Approvals, questions, failures and finished turns. Mute one Chat from its menu.",
    keywords: "chat notification notifications alert sound badge dock mute",
    section: "attention",
  },
  {
    title: "Default terminal folder",
    description: "Changes apply to new terminals.",
    keywords:
      "terminal shell home folder default directory working directory path start",
    section: "terminal",
  },
  {
    title: "Open links",
    description: `Links in Chats, tickets and Documents. ${isWindowsPlatform() ? "Ctrl-click" : "⌘-click"} always opens your browser.`,
    keywords:
      "browser web link links ask each time in ticketd default browser external",
    section: "browser",
  },
  {
    title: "Clear browsing data",
    description: "Signs you out of every site and clears cookies and cache.",
    keywords:
      "browser sign in sign out cookies cache session website storage clear",
    section: "browser",
  },
  {
    title: "Show icon in menu bar",
    description:
      "Left-click opens Quick Capture. Right-click opens the ticketd menu.",
    keywords: "tray icon menu bar quick capture status bar",
    section: "quick-capture",
  },
  {
    title: "Keep running in tray when closing the window",
    description:
      "Closing the window hides ticketd. Active work always stays in the tray.",
    keywords: "tray background close window hide quit",
    section: "quick-capture",
  },
  {
    title: "Open Quick Capture",
    description: "Works in any app. Also listed in Help › Keyboard shortcuts.",
    keywords: "global shortcut hotkey keybinding quick capture ticket document",
    section: "quick-capture",
  },
  {
    title: "Screen Recording permission",
    description: "Required on macOS to capture windows and selected regions.",
    keywords:
      "screenshot screen capture permission privacy macos system settings",
    section: "quick-capture",
    macOnly: true,
  },
  {
    title: "Location",
    description:
      "The app and the ticketd command both read and write this file.",
    keywords:
      "workspace file path folder sqlite database finder show copy format version size tickets documents plans count where",
    section: "backups-export",
  },
  {
    title: "Tags",
    description: sectionMeta("tags").lede,
    keywords: "classification type bug design new group",
    section: "tags",
  },
  {
    title: "Ticket types",
    description: sectionMeta("ticket-types").lede,
    keywords:
      "bug feature task category starting description fields default agent",
    section: "ticket-types",
  },
  {
    title: "Templates",
    description: sectionMeta("templates").lede,
    keywords: "ready made setup gallery kind of work example workflows agents",
    section: "templates",
  },
  {
    title: "Storage",
    description: sectionMeta("files").lede,
    section: "files",
  },
  {
    title: "Worktrees",
    description: WORKTREES_CAPTION,
    keywords: "git local checkouts size last file edit folder refresh",
    section: "files",
  },
  {
    title: "New attachments",
    description: "Existing attachments stay where they are.",
    keywords:
      "files drive local storage uploads attachments this computer included in backups works offline google drive attach picker folder change folder uploads sync folder",
    section: "files",
  },
  {
    title: "Google account",
    description: "The one Workspace sync uses.",
    keywords:
      "files drive sign in signed out another account switch email google",
    section: "files",
  },
  {
    title: "Restore points",
    description:
      "Copies to come back to, saved on this computer every day. The last 7 are kept.",
    keywords:
      "backup back up now copy save daily restore recover replace undo safety file earlier version",
    section: "backups-export",
  },
  {
    title: "Workspace as JSON",
    description:
      "Every ticket, Document and Plan, Trash included, in one file.",
    keywords: "export json snapshot download trash",
    section: "backups-export",
  },
  {
    title: "A ticket or Document as Markdown",
    description: "With its files, from the command line.",
    keywords:
      "export command line cli terminal export-markdown manifest folder portable",
    section: "backups-export",
  },
  {
    title: "Command line",
    description:
      "Lets your agents and terminals run ticketd on this Workspace.",
    keywords:
      "command-line tool path terminal install cli check again executable password administrator replace older",
    section: "command-line",
  },
  {
    title: "Quick reference for agents",
    description:
      "Copy a command, then replace the words in color with your own values.",
    keywords: "commands examples copy cli",
    section: "command-line",
  },
  {
    title: "Agent skills",
    description:
      "Teaches the agents on this computer to use ticketd without being told.",
    keywords: "claude code codex agent install update skill",
    section: "agent-skills",
  },
  {
    title: "Chat apps on this computer",
    description:
      "The skill calls the ticketd command from Command line. To run these agents inside ticketd, see Chat apps.",
    keywords: "claude codex detected replace check again",
    section: "agent-skills",
  },
  {
    title: "On this computer",
    description: "To use ticketd from an agent’s terminal, see Agent skills.",
    keywords:
      "chat apps agents harness claude code codex antigravity installed detected version signed in check again copy command",
    section: "agents",
  },
  {
    title: "Instructions",
    description: "Tell agents how you work in this Workspace.",
    keywords: "instructions guide workflow conventions",
    section: "instructions",
  },
  {
    title: "Start ticketd when you sign in",
    description: "Scheduled Automations run only while ticketd is running.",
    keywords:
      "automation automations login startup autostart launch background tray boot schedule",
    section: "automations",
  },
  {
    title: "Open Automations",
    description: "Build them, and choose which ones run on this computer.",
    keywords:
      "automation automations build schedule agents steps experimental beta preview",
    section: "automations",
  },
  {
    title: "Workflow",
    description: "See statuses and fields for this Workspace or a Project.",
    keywords: "workflow statuses fields custom built-in project workspace",
    section: "workflow",
  },
  {
    title: "Workspace sync",
    description: "Keep this Workspace the same on your other computers.",
    keywords:
      "sync cloud connect account desktops folder storage google drive s3 aws bucket profile prefix sso sign in",
    section: "workspace-sync",
  },
  {
    title: "Computers",
    description: "This computer",
    keywords:
      "rename name this computer desktop device ticket code last change",
    section: "workspace-sync",
    syncConnectedOnly: true,
  },
  {
    title: "Check for changes every",
    description: "Your own changes upload right after each save.",
    keywords: "check interval seconds poll sync frequency options",
    section: "workspace-sync",
    syncConnectedOnly: true,
  },
  {
    title: "Files from your other computers",
    description: "Download when opened",
    keywords:
      "attachments download automatically every file works offline saves disk space files",
    section: "workspace-sync",
    syncConnectedOnly: true,
  },
  {
    title: "Stop syncing on this computer",
    description: "Your files stay in Drive and on this computer.",
    keywords:
      "disconnect google drive s3 sign out account remove unlink stop syncing",
    section: "workspace-sync",
    syncConnectedOnly: true,
  },
  {
    title: "Ticket sources",
    description: "Bring issues from your other trackers in as tickets.",
    keywords:
      "source sources connection connections provider account discovery refresh github linear jira issues import",
    section: "ticket-sources",
  },
  {
    title: "Plugins",
    description: sectionMeta("plugins").lede,
    keywords: "connectors services linear api key keychain sign in disconnect",
    section: "plugins",
  },
  {
    title: "Source Control",
    description:
      "Use your GitHub CLI login to see review and checks on linked pull requests.",
    keywords:
      "github gh cli sign in login account project pin pull requests pr watches review checks",
    section: "source-control",
  },
  {
    title: "Everywhere",
    description:
      "Letter keys pause while you type or while a dialog or menu is open.",
    keywords:
      "keyboard shortcuts keys hotkeys capture new chat add settings find",
    section: "keyboard-shortcuts",
  },
  {
    title: "Lists",
    description: SCOPE_CAPTIONS.Lists,
    keywords:
      "keyboard shortcuts keys hotkeys arrows enter space select home end divider resize",
    section: "keyboard-shortcuts",
  },
  {
    title: "Ticket",
    description: "On the open ticket, or the focused one in a list or board.",
    keywords:
      "keyboard shortcuts keys hotkeys edit description new ticket create",
    section: "keyboard-shortcuts",
  },
  {
    title: "Chat",
    description: "In a Chat's message box and its requests.",
    keywords: "keyboard shortcuts keys hotkeys chat send queue stop model",
    section: "keyboard-shortcuts",
  },
  {
    title: "Dialogs and menus",
    description: "In any dialog, menu or sheet.",
    keywords: "keyboard shortcuts keys hotkeys escape esc close",
    section: "keyboard-shortcuts",
  },
  {
    title: "Detailed logging",
    description:
      "Turn it on, repeat what went wrong, then save a report to attach to a GitHub issue.",
    keywords:
      "diagnostics debug log level verbose troubleshoot ticketd_log report bug issue support export zip start save",
    section: "diagnostics",
  },
  {
    title: "Log files",
    description: "Kept for 7 days on this computer.",
    keywords: "diagnostics logs folder open finder",
    section: "diagnostics",
  },
  {
    title: "Recent errors",
    description: "From the last 7 days of logs.",
    keywords: "diagnostics crash failure warning unexpected quit",
    section: "diagnostics",
  },
  {
    title: "Check for updates automatically",
    description:
      "Once a day, from GitHub. Nothing about you or your Workspace is sent.",
    keywords: "version upgrade download install restart check",
    section: "about",
  },
  {
    title: "Documentation",
    description: "Guides for the desktop app and the command line.",
    keywords: "about version help docs guides",
    section: "about",
  },
  {
    title: "Report an issue",
    description: "Opens GitHub’s bug form with your version filled in.",
    keywords: "about version bug feedback tracker help",
    section: "about",
  },
  {
    title: "Privacy",
    description:
      "What stays on this computer, and what each integration sends.",
    keywords: "analytics offline account data",
    section: "about",
  },
  {
    title: "Third-party notices",
    description: "Licenses for the libraries and fonts ticketd ships with.",
    keywords: "licenses open source libraries fonts",
    section: "about",
  },
  {
    title: "Star on GitHub",
    description: "Helps other people find ticketd.",
    keywords: "support sponsor donate star favourite repository",
    section: "about",
  },
];

/**
 * Rows that About shows only sometimes. The Buy me a coffee card appears once
 * the maintainer's page is known, so Search lists it only then.
 */
export function supportEntries(
  coffeeUrl: string | null = BUY_ME_A_COFFEE_URL,
): SettingsEntry[] {
  return coffeeUrl
    ? [
        {
          title: "Buy me a coffee",
          description: "Helps one maintainer keep ticketd going.",
          keywords: "support sponsor donate tip ko-fi kofi",
          section: "about",
        },
      ]
    : [];
}

/**
 * What a connection adds to Search: its row in the Ticket sources table, then
 * the rows its own page has. `label` is the name the table shows (a saved
 * connection may be renamed); `name` is the source's.
 */
export function sourceEntries(
  connection: string,
  name: string,
  fields: string[] = [],
  label: string = name,
  section: SettingsPageId = `source-${connection}`,
): SettingsEntry[] {
  if (connection === "github")
    return [
      {
        title: "GitHub",
        description:
          "Your GitHub issues arrive as tickets. Edit them in GitHub.",
        keywords: "GitHub issue import source sources",
        section: "ticket-sources",
      },
      {
        title: "Repositories",
        description: "Choose which GitHub issues arrive as tickets.",
        keywords:
          "GitHub rules repository assignee labels import issue preview refresh remove filters",
        section,
      },
    ];
  return [
    {
      title: label,
      description: `Issues from ${name}, brought in as tickets.`,
      keywords: `${name} source sources connection account ${connection}`,
      section: "ticket-sources",
    },
    {
      title: "Connection",
      description: `ticketd uses your own ${name} permissions.`,
      keywords: `${name} account sign in token permissions check connection ${connection}`,
      section,
    },
    {
      title: "Discovery",
      description: `Matching issues are imported as tickets on the next sync. Nothing is changed in ${name}.`,
      keywords: `${name} rules ${fields.join(" ")} import issues preview save ${connection}`,
      section,
    },
    {
      title: "Sync",
      description: "Agents can sync without the desktop open",
      keywords: `${name} refresh schedule source refresh command sync now ${connection}`,
      section,
    },
  ];
}

/** Letters and digits of any alphabet; everything else separates words. */
const WORD = /[\p{L}\p{N}]+/gu;

function words(text: string | undefined): string[] {
  return text?.toLowerCase().match(WORD) ?? [];
}

/** Whether every query word starts some word of `text`: "back" finds "Back up", "board" does not find "Keyboard". */
function matchesWords(text: string | undefined, terms: readonly string[]) {
  const found = words(text);
  return terms.every((term) => found.some((word) => word.startsWith(term)));
}

/** Other names a page answers to, besides its title: what it was called before, and what people say. */
const PAGE_NAMES: Partial<Record<SettingsSectionId, string>> = {
  files: "files attachments",
  "ticket-sources": "sources",
};

const SECTIONS_BY_ID = new Map<string, (typeof SETTINGS_SECTIONS)[number]>(
  SETTINGS_SECTIONS.map((section) => [section.id, section]),
);

/** Where the page sits in the sidebar; a connection or an agent follows the page it opens under. */
function sidebarPosition(page: SettingsPageId) {
  const section = navSectionOf(page);
  return section === null
    ? Number.MAX_SAFE_INTEGER
    : SETTINGS_SECTIONS.findIndex((candidate) => candidate.id === section);
}

/** The text a page is known by: its title, then the other names it answers to. */
function pageNameOf(page: SettingsPageId) {
  const section = SECTIONS_BY_ID.get(page);
  return section ? `${section.label} ${PAGE_NAMES[section.id] ?? ""}` : "";
}

/**
 * The entries that match `query`, best first:
 * 1. the page's own title (a search for "files" lists the Storage page's rows
 *    before any row that only mentions files elsewhere),
 * 2. the row's title, 3. its description, 4. its keywords,
 * 5. words spread over those and the page title.
 * A query matches by word beginnings, never inside a word, and every word of
 * it must match. Equal ranks keep the sidebar's order of pages, then the
 * registry's order of rows. An empty query matches nothing.
 */
export function searchSettings<T extends SettingsEntry>(
  query: string,
  entries: readonly T[],
): T[] {
  const terms = words(query);
  if (terms.length === 0) return [];
  const ranked: { entry: T; rank: number; page: number; index: number }[] = [];
  entries.forEach((entry, index) => {
    const pageName = pageNameOf(entry.section);
    const rank = matchesWords(pageName, terms)
      ? 0
      : matchesWords(entry.title, terms)
        ? 1
        : matchesWords(entry.description, terms)
          ? 2
          : matchesWords(entry.keywords, terms)
            ? 3
            : matchesWords(
                  `${entry.title} ${entry.description} ${entry.keywords ?? ""} ${pageName}`,
                  terms,
                )
              ? 4
              : -1;
    if (rank >= 0)
      ranked.push({ entry, rank, page: sidebarPosition(entry.section), index });
  });
  ranked.sort(
    (a, b) => a.rank - b.rank || a.page - b.page || a.index - b.index,
  );
  return ranked.map(({ entry }) => entry);
}

/**
 * `text` cut around the first place `query` matches: [before, match, after].
 * Marks the whole query where it stands at a word start, else its first word
 * that does.
 */
export function splitMatch(
  text: string,
  query: string,
): [string, string, string] {
  const lower = text.toLowerCase();
  const startsWord = (at: number) =>
    at === 0 || !/[\p{L}\p{N}]/u.test(lower[at - 1] ?? "");
  const find = (needle: string) => {
    for (
      let at = lower.indexOf(needle);
      at >= 0;
      at = lower.indexOf(needle, at + 1)
    )
      if (startsWord(at)) return at;
    return -1;
  };
  const needle = query.trim().toLowerCase();
  const candidates = needle ? [needle, ...words(needle)] : [];
  for (const candidate of candidates) {
    const at = find(candidate);
    if (at >= 0)
      return [
        text.slice(0, at),
        text.slice(at, at + candidate.length),
        text.slice(at + candidate.length),
      ];
  }
  return [text, "", ""];
}
