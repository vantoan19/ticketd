import { windowClient } from "@/lib/api/window";
import { themeFade } from "@/lib/motion-tokens";
import { useEffect, useSyncExternalStore } from "react";
import { g, type Infer } from "@/lib/wire-guard";

/** The widths where an unchosen sidebar folds to its rail. public/theme.js repeats it. */
export const SIDEBAR_FOLD_QUERY = "(min-width: 768px) and (max-width: 1179px)";

const pinIds = g.array(g.string()).optional();
const sidebarPinGroups = g.object({
  agents: pinIds,
  projects: pinIds,
  plans: pinIds,
});
export type SidebarListKind = keyof Infer<typeof sidebarPinGroups>;

/** Personal, per-computer interface choices. They never leave this machine. */
const preferencesSchema = g.object({
  theme: g.enum(["system", "light", "dark"]).catch("system"),
  openTickets: g.enum(["split", "expanded"]).catch("split"),
  /** Read a Document beside the list ("split") or at full width ("expanded"); the reader's toggle sets it. */
  openDocuments: g.enum(["split", "expanded"]).catch("split"),
  /** Open a file beside the list or at full width. */
  openFiles: g.enum(["split", "expanded"]).catch("split"),
  ticketLayout: g.enum(["list", "board"]).catch("list"),
  ticketGrouping: g.enum(["status", "type"]).optional().catch(undefined),
  /** Which Plans have their List’s Done group open on this computer. */
  planListDone: g.record(g.string(), g.boolean()).catch({}),
  /** The newest Plan activity seen in Overview, saved on this computer. */
  planLastLook: g.record(g.string(), g.iso.datetime()).catch({}),
  /** `auto` follows the window width until the person folds or opens it. */
  sidebar: g.enum(["auto", "folded", "open"]).catch("auto"),
  /** Which long sidebar groups are open, by group. */
  sidebarGroups: g.record(g.string(), g.boolean()).catch({}),
  /** When each Project and Plan was last opened here, by id. */
  sidebarOpened: g.record(g.string(), g.number()).catch({}),
  /** Pin order by Workspace and record type, local to this WebView user. */
  sidebarPins: g.record(g.string(), sidebarPinGroups).catch({}),
  ticketRows: g.enum(["detailed", "simple"]).catch("simple"),
  /** "Sort by" of each list, by Project ID, "all" or "unlinked"; unset is newest created. */
  ticketSort: g
    .record(
      g.string(),
      g.object({ by: g.string(), name: g.string(), descending: g.boolean() }),
    )
    .optional()
    .catch(undefined),
  followCreated: g.boolean().catch(true),
  /** Settings > Attention > Chat notifications. On by default; it takes effect once notifications are allowed. */
  notifyChats: g.boolean().catch(true),
  /** The viewer's Details panel (I, or "…" > Show details), kept between files. */
  attachmentDetails: g.boolean().catch(false),
  /** The log stage's Wrap lines, kept between files. On by default. */
  attachmentWrap: g.boolean().catch(true),
  /** What Documents opens on: the work in progress, or the Documents opened lately. */
  documentsView: g.enum(["current", "recent"]).catch("current"),
  /** The order of Recent. */
  documentsSort: g.enum(["opened", "updated", "title"]).catch("opened"),
  /** Which Current work groups are open, by Plan id or `finished`; unset follows the default. */
  documentGroups: g.record(g.string(), g.boolean()).catch({}),
  /** Which groups in the Files list are open. */
  fileGroups: g.record(g.string(), g.boolean()).catch({}),
  /** Set up ticketd was hidden from its panel bar. The page stays findable by search. */
  setupHidden: g.boolean().catch(false),
  /** Every Set up ticketd step was ticked once; nothing comes back to Settings after that. */
  setupFinished: g.boolean().catch(false),
  /** The Settings page last used; Settings opens on it when nothing needs the person. */
  settingsPage: g.string().catch("appearance"),
  /** Where web links in Chats, tickets, Plans and Documents open on this computer. */
  browserOpenLinks: g.enum(["ask", "in-app", "external"]).catch("ask"),
});

export type Preferences = Infer<typeof preferencesSchema>;
export type ThemePreference = Preferences["theme"];
export type OpenTicketsPreference = Preferences["openTickets"];
export type BrowserOpenLinksPreference = Preferences["browserOpenLinks"];

const STORAGE_KEY = "ticketd.preferences";
const DEFAULTS: Preferences = {
  theme: "system",
  openTickets: "split",
  openDocuments: "split",
  openFiles: "split",
  ticketLayout: "list",
  planListDone: {},
  planLastLook: {},
  sidebar: "auto",
  sidebarGroups: {},
  sidebarOpened: {},
  sidebarPins: {},
  ticketRows: "simple",
  followCreated: true,
  notifyChats: true,
  attachmentDetails: false,
  attachmentWrap: true,
  documentsView: "current",
  documentsSort: "opened",
  documentGroups: {},
  fileGroups: {},
  setupHidden: false,
  setupFinished: false,
  settingsPage: "appearance",
  browserOpenLinks: "ask",
};
const DARK_QUERY = "(prefers-color-scheme: dark)";

function readRaw(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

/** Unreadable or unknown stored values fall back to the defaults. */
function parsePreferences(raw: string | null): Preferences {
  if (raw === null) return DEFAULTS;
  try {
    const stored = JSON.parse(raw) as Record<string, unknown>;
    // Once a true/false choice. Only `true` was surely chosen: `false` was
    // also written by saving any other preference.
    if (stored.sidebar === undefined && stored.sidebarCollapsed === true)
      stored.sidebar = "folded";
    return preferencesSchema.parse(stored);
  } catch {
    return DEFAULTS;
  }
}

export function loadPreferences(): Preferences {
  return parsePreferences(readRaw());
}

/** Light or Dark for a theme choice; System follows the operating system. */
export function resolveTheme(
  theme: ThemePreference,
  systemDark: boolean,
): "light" | "dark" {
  return theme === "system" ? (systemDark ? "dark" : "light") : theme;
}

/**
 * Applies the resolved theme at the document root. `data-theme` drives the
 * color tokens and `color-scheme` (native menus, scrollbars); the `dark`
 * class drives Tailwind's `dark:` variants.
 */
export function applyTheme(resolved: "light" | "dark") {
  const root = document.documentElement;
  root.dataset.theme = resolved;
  root.classList.toggle("dark", resolved === "dark");
  root.style.colorScheme = resolved;
}

const FADING_ATTRIBUTE = "data-theme-fading";
let fadeTimer: number | undefined;

/**
 * Moves the window to another theme: every color crossfades over `--dur-theme`
 * (styles.css). `data-theme-fading` on the root switches that transition on
 * for the length of the fade only, so launch and ordinary hovers are untouched.
 * The window color behind a transparent macOS title bar is set by the window
 * client at once; CSS cannot fade it. Reduced motion or a held key zeroes the token, and the
 * theme then changes in one frame. Launch uses `applyTheme` and never fades.
 */
export function changeTheme(resolved: "light" | "dark") {
  const root = document.documentElement;
  const fade = themeFade();
  if (root.dataset.theme === resolved || !fade) {
    applyTheme(resolved);
    return;
  }
  window.clearTimeout(fadeTimer);
  root.setAttribute(FADING_ATTRIBUTE, "");
  applyTheme(resolved);
  fadeTimer = window.setTimeout(
    () => root.removeAttribute(FADING_ATTRIBUTE),
    fade * 1000,
  );
}

function systemPrefersDark(): boolean {
  return window.matchMedia(DARK_QUERY).matches;
}

const listeners = new Set<() => void>();
let snapshotRaw: string | null | undefined;
let snapshot: Preferences = DEFAULTS;

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

// The snapshot is cached per stored string so React sees a stable object.
function getSnapshot(): Preferences {
  const raw = readRaw();
  if (raw !== snapshotRaw) {
    snapshotRaw = raw;
    snapshot = parsePreferences(raw);
  }
  return snapshot;
}

/**
 * Stores one choice. Returns false when it could not be saved; the choice then
 * stays unchanged, so the control never shows a value that will not persist.
 */
export function setPreference<K extends keyof Preferences>(
  key: K,
  value: Preferences[K],
): boolean {
  try {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ ...getSnapshot(), [key]: value }),
    );
  } catch {
    return false;
  }
  listeners.forEach((listener) => listener());
  return true;
}

const NO_SIDEBAR_PINS: readonly string[] = [];

export function sidebarPinsFor(
  preferences: Preferences,
  workspace: string,
  kind: SidebarListKind,
): readonly string[] {
  return preferences.sidebarPins[workspace]?.[kind] ?? NO_SIDEBAR_PINS;
}

export function setSidebarPin(
  workspace: string,
  kind: SidebarListKind,
  id: string,
  pinned: boolean,
): boolean {
  const preferences = getSnapshot();
  const pins = sidebarPinsFor(preferences, workspace, kind);
  if (pins.includes(id) === pinned) return true;
  return setPreference("sidebarPins", {
    ...preferences.sidebarPins,
    [workspace]: {
      ...preferences.sidebarPins[workspace],
      [kind]: pinned ? [...pins, id] : pins.filter((pin) => pin !== id),
    },
  });
}

/**
 * Remembers that a Project or Plan was opened, for the sidebar's order on the
 * next launch. Writes quietly without notifying `usePreferences()` subscribers
 * because nothing sorts live on `sidebarOpened`, so opening a Plan does not
 * trigger a second full-app draw.
 */
export function rememberOpened(id: string) {
  const current = getSnapshot();
  const next: Preferences = {
    ...current,
    sidebarOpened: { ...current.sidebarOpened, [id]: Date.now() },
  };
  try {
    const raw = JSON.stringify(next);
    localStorage.setItem(STORAGE_KEY, raw);
    snapshotRaw = raw;
    snapshot = next;
  } catch {
    // Best-effort sidebar ordering; ignore storage failures.
  }
}

/** Keep the Done disclosure usable for this session when storage fails. */
export function setPlanListDone(planId: string, open: boolean): boolean {
  const current = getSnapshot();
  const planListDone = { ...current.planListDone, [planId]: open };
  if (setPreference("planListDone", planListDone)) return true;
  snapshot = { ...current, planListDone };
  listeners.forEach((listener) => listener());
  return false;
}

export function usePreferences(): Preferences {
  return useSyncExternalStore(subscribe, getSnapshot, () => DEFAULTS);
}

function subscribeToFoldWidth(listener: () => void) {
  const media = window.matchMedia(SIDEBAR_FOLD_QUERY);
  media.addEventListener("change", listener);
  return () => media.removeEventListener("change", listener);
}

/** Whether the sidebar is folded to its rail (the narrow sheet aside). */
export function useSidebarFolded(): boolean {
  const { sidebar } = usePreferences();
  const narrow = useSyncExternalStore(
    subscribeToFoldWidth,
    () => window.matchMedia(SIDEBAR_FOLD_QUERY).matches,
    () => false,
  );
  return sidebar === "auto" ? narrow : sidebar === "folded";
}

function subscribeToSystemTheme(listener: () => void) {
  const media = window.matchMedia(DARK_QUERY);
  media.addEventListener("change", listener);
  return () => media.removeEventListener("change", listener);
}

/** True when the resolved theme is dark (the choice, else the operating system). */
export function useDarkTheme(): boolean {
  const { theme } = usePreferences();
  const systemDark = useSyncExternalStore(
    subscribeToSystemTheme,
    systemPrefersDark,
    () => false,
  );
  return resolveTheme(theme, systemDark) === "dark";
}

const SYSTEM_THEME_KEY = "ticketd.system-theme";

function recallSystemDark(): boolean | null {
  try {
    const raw = localStorage.getItem(SYSTEM_THEME_KEY);
    return raw === "dark" ? true : raw === "light" ? false : null;
  } catch {
    return null;
  }
}

/**
 * Whether the operating system is dark right now: true, false, or null when
 * unknown. Light and Dark also set the native window theme, which changes what
 * the page's media query reports, so the query only speaks for the operating
 * system while the choice is System. It is remembered then and read back while
 * Light or Dark is chosen.
 */
export function useSystemDark(): boolean | null {
  const { theme } = usePreferences();
  const live = useSyncExternalStore(
    subscribeToSystemTheme,
    systemPrefersDark,
    () => false,
  );
  useEffect(() => {
    if (theme !== "system") return;
    try {
      localStorage.setItem(SYSTEM_THEME_KEY, live ? "dark" : "light");
    } catch {
      // Nothing to remember it in; the next System choice records it again.
    }
  }, [theme, live]);
  return theme === "system" ? live : recallSystemDark();
}

/** Keeps the document root in step with the choice and the operating system. */
export function useThemeSync() {
  const dark = useDarkTheme();
  const { theme } = usePreferences();
  // public/theme.js applies the stored theme before the first paint.
  useEffect(() => changeTheme(dark ? "dark" : "light"), [dark]);
  useEffect(() => syncWindowTheme(theme), [theme]);
  useEffect(() => syncWindowColor(dark ? "dark" : "light"), [dark]);
}

/**
 * The title bar and native dialogs follow the choice too; System hands
 * control back to the operating system.
 */
function syncWindowTheme(theme: ThemePreference) {
  void windowClient.setTheme(theme === "system" ? null : theme);
}

/** The transparent macOS title bar shows the window color: the canvas. */
function syncWindowColor(resolved: "light" | "dark") {
  void windowClient.setBackgroundColor(
    resolved === "dark" ? "#101010" : "#FFFFFF",
  );
}
