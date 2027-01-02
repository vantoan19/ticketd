import {
  Archive,
  Bell,
  BookOpenText,
  Bot,
  CircleDot,
  Calendar,
  Contrast,
  GitBranch,
  Globe,
  HardDrive,
  Info,
  Keyboard,
  LayoutGrid,
  ListChecks,
  Puzzle,
  Plug,
  RefreshCw,
  ScrollText,
  Search,
  Shapes,
  Tag,
  Terminal,
  Workflow,
  Zap,
  type SettingsIcon,
} from "@/features/settings/icons";
import type {
  SettingsPageId,
  SettingsSectionId,
} from "@/features/settings/settings-routes";

export const WORKTREES_CAPTION = "Sizes are from the last measurement.";

export {
  SEARCH_INPUT_ID,
  agentPageId,
  initialSettingsPage,
  isSettingsSectionAvailable,
  navSectionOf,
  resolveSettingsPage,
  settingsCardId,
  type LegacySettingsPageId,
  type SettingsOpening,
  type SettingsPageId,
  type SettingsSectionId,
} from "@/features/settings/settings-routes";

export type SettingsGroup =
  "Settings" | "Preferences" | "Workspace" | "AI" | "Connections" | "Help";

/**
 * The Settings pages, in nav order. The nav is built from this array and every
 * entry has a page in `pages/`; add a page here and its file together. `job`
 * is the one line under the page's title: what the page is for, in the
 * person's words (backticks mark a command). Search reads it too.
 *
 * Connections are not listed: the sidebar never lists individual things. A
 * connection is a row on Ticket sources that opens in place (`source-<id>`,
 * see `SettingsDrillIn`).
 */
export const SETTINGS_SECTIONS = [
  // Above the groups, with no heading, until it is finished or hidden.
  {
    id: "setup",
    label: "Set up ticketd",
    group: "Settings",
    icon: ListChecks,
    job: "Finish the few things that make ticketd useful with your agents.",
  },
  {
    id: "appearance",
    label: "Appearance",
    group: "Preferences",
    icon: Contrast,
    job: "Choose a theme and how tickets open on this computer.",
  },
  {
    id: "today",
    label: "Today",
    group: "Preferences",
    icon: Calendar,
    job: "What ticketd opens on, and who helps you plan your day.",
  },
  {
    id: "attention",
    label: "Attention",
    group: "Preferences",
    icon: Bell,
    job: "What reaches your Inbox, and when ticketd notifies you.",
  },
  {
    id: "terminal",
    label: "Terminal",
    group: "Preferences",
    icon: Terminal,
    job: "Choose where a shell starts when the Chat, ticket or Plan has no folder on this computer.",
  },
  {
    id: "browser",
    label: "Browser",
    group: "Preferences",
    icon: Globe,
    job: "How links open, and what the Browser remembers on this computer.",
  },
  {
    id: "quick-capture",
    label: "Quick capture",
    group: "Preferences",
    icon: Zap,
    job: "Create tickets and Documents from the menu bar or any app on this computer.",
  },
  {
    id: "workspace-sync",
    label: "Workspace sync",
    group: "Workspace",
    icon: RefreshCw,
    job: "Keep this Workspace the same on your other computers.",
  },
  {
    id: "files",
    label: "Storage",
    group: "Workspace",
    icon: HardDrive,
    job: "Local worktrees, Chat folders and attachment storage.",
  },
  {
    id: "backups-export",
    label: "Backups & export",
    group: "Workspace",
    icon: Archive,
    job: "Where this Workspace lives, copies you can go back to, and how to take it with you.",
  },
  {
    id: "tags",
    label: "Tags",
    group: "Workspace",
    icon: Tag,
    job: "Manage tags and group scope for Tickets, Documents, and Files.",
  },
  {
    id: "ticket-types",
    label: "Ticket types",
    group: "Workspace",
    icon: Shapes,
    job: "What each kind of ticket asks for, and the workflow it follows.",
  },
  {
    id: "workflow",
    label: "Workflow",
    group: "Workspace",
    icon: Workflow,
    job: "See statuses and fields for this Workspace or a Project.",
  },
  {
    id: "templates",
    label: "Templates",
    group: "Workspace",
    icon: LayoutGrid,
    job: "Ready-made setups for different kinds of work, and your own.",
  },
  {
    id: "command-line",
    label: "Command line",
    group: "AI",
    icon: Terminal,
    job: "Lets your agents and terminals run `ticketd` on this Workspace.",
  },
  {
    id: "agent-skills",
    label: "Agent skills",
    group: "AI",
    icon: Puzzle,
    job: "Teaches the agents on this computer to use ticketd without being told.",
  },
  {
    id: "agents",
    label: "Chat apps",
    group: "AI",
    icon: Bot,
    job: "Manage the apps that run Chats on this computer.",
  },
  {
    id: "instructions",
    label: "Instructions",
    group: "AI",
    icon: BookOpenText,
    job: "Tell agents how you work in this Workspace.",
  },
  {
    id: "automations",
    label: "Automations",
    group: "AI",
    icon: Workflow,
    job: "Let agents and steps work on your tickets by themselves.",
  },
  {
    id: "ticket-sources",
    label: "Ticket sources",
    group: "Connections",
    icon: CircleDot,
    job: "Bring issues from your other trackers in as tickets.",
  },
  {
    id: "plugins",
    label: "Plugins",
    group: "Connections",
    icon: Plug,
    job: "Let your agents use the services you work in.",
  },
  {
    id: "source-control",
    label: "Source Control",
    group: "Connections",
    icon: GitBranch,
    job: "Use your GitHub CLI login to see review and checks on linked pull requests.",
  },
  {
    id: "keyboard-shortcuts",
    label: "Keyboard shortcuts",
    group: "Help",
    icon: Keyboard,
    job: "Every keyboard shortcut in one list.",
  },
  {
    id: "diagnostics",
    label: "Diagnostics",
    group: "Help",
    icon: ScrollText,
    job: "Gather what’s needed to report a problem.",
  },
  {
    id: "about",
    label: "About",
    group: "Help",
    icon: Info,
    job: "Your version, updates, and ways to support ticketd.",
  },
] as const satisfies readonly {
  id: SettingsSectionId;
  label: string;
  group: SettingsGroup;
  icon: SettingsIcon;
  job: string;
}[];

export const SETTINGS_GROUPS: SettingsGroup[] = [
  "Preferences",
  "Workspace",
  "AI",
  "Connections",
  "Help",
];

/** What every page names itself with: its breadcrumb, header icon and job line. */
export interface SettingsPageMeta {
  group: string;
  label: string;
  icon: SettingsIcon;
  lede: string;
}

/** The entry for a section, to spread onto its `SettingsPage`. */
export function sectionMeta(id: SettingsSectionId): SettingsPageMeta {
  const section = SETTINGS_SECTIONS.find((candidate) => candidate.id === id);
  if (!section) throw new Error(`Unknown settings section ${id}`);
  return {
    group: section.group,
    label: section.label,
    icon: section.icon,
    lede: section.job,
  };
}

/** Search is opened by typing in the nav's field, not from a group. */
export const SEARCH_PAGE: SettingsPageMeta = {
  group: "Settings",
  label: "Search",
  icon: Search,
  lede: "Find any setting by name.",
};

/** A connection's page, for Search results: it opens in place under Ticket sources. */
export function sourceSection(
  provider: string,
  name: string,
  iconSvg?: string | null,
  id: SettingsPageId = `source-${provider}`,
) {
  return {
    id,
    label: name,
    group: "Connections" as const,
    icon: CircleDot as SettingsIcon,
    iconSvg,
  };
}
