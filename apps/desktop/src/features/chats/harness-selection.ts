import { useEffect, useRef, useSyncExternalStore, type RefObject } from "react";
import { z } from "zod";
import type { HarnessOptions, SettingOption } from "@/features/chats/client";

/**
 * New Chat's model, effort and permission for one target (#368). `null` is
 * the harness's own setting: nothing is passed and the harness decides.
 */
export type Pick = {
  model: string | null;
  effort: string | null;
  permission: string | null;
};

export const NO_PICK: Pick = { model: null, effort: null, permission: null };

export type SelectionCatalog = {
  options: HarnessOptions | null;
  error: string | null;
  stale: boolean;
  version: string | null;
  phase: "idle" | "loading" | "done";
};

export type NewChatSelection = {
  offered: HarnessOptions | undefined;
  optionsReady: boolean;
  loading: boolean;
  stale: boolean;
  pick: Pick;
};

/**
 * Storage key for one selectable target. Named accounts are scoped by account
 * id while System login (and single-account harnesses) keep the bare harness id
 * for compatibility with previously saved picks.
 */
export function pickTargetKey(
  harnessId: string,
  accountId?: string | null,
): string {
  return accountId ? `${harnessId}:${accountId}` : harnessId;
}

const STORAGE_KEY = "ticketd.chat-picks";
const picksSchema = z.record(
  z.string(),
  z.object({
    model: z.string().nullable().catch(null),
    effort: z.string().nullable().catch(null),
    permission: z.string().nullable().catch(null),
  }),
);

function stored(): Record<string, Pick> {
  try {
    return picksSchema.parse(
      JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}"),
    );
  } catch {
    return {};
  }
}

/** The last pick made for a harness target on this computer, as the next New Chat's start. */
export function rememberedPick(
  harnessId: string,
  accountId?: string | null,
): Pick {
  return stored()[pickTargetKey(harnessId, accountId)] ?? NO_PICK;
}

/** Remembers a pick for the harness target's next New Chat. Never fails a choice. */
export function rememberPick(
  harnessId: string,
  pick: Pick,
  accountId?: string | null,
) {
  try {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        ...stored(),
        [pickTargetKey(harnessId, accountId)]: pick,
      }),
    );
  } catch {
    // Remembering is a convenience; the choice itself still applies.
  }
}

const HARNESS_KEY = "ticketd.chat-harness";

/** The harness the last New Chat was set to on this computer. */
export function rememberedHarness(): string | null {
  try {
    return localStorage.getItem(HARNESS_KEY);
  } catch {
    return null;
  }
}

export function rememberHarness(harnessId: string) {
  try {
    localStorage.setItem(HARNESS_KEY, harnessId);
  } catch {
    // A convenience only.
  }
}

let tabHarness: string | null = null;
const tabHarnessListeners = new Set<() => void>();

/** The New Chat on screen in a tab says which harness its message box will use. */
export function showTabHarness(harnessId: string) {
  if (harnessId === tabHarness) return;
  tabHarness = harnessId;
  for (const listener of tabHarnessListeners) listener();
}

const onTabHarness = (listener: () => void) => {
  tabHarnessListeners.add(listener);
  return () => void tabHarnessListeners.delete(listener);
};

/** The harness a New Chat tab stands for, or null before one is known. */
export const useTabHarness = () =>
  useSyncExternalStore(onTabHarness, () => tabHarness) ?? rememberedHarness();

type Model = HarnessOptions["models"][number];

/**
 * The model a pick runs on: the allowed picked model, else the allowed model
 * the harness marks default, else the first allowed model.
 */
export function modelOf(
  options: HarnessOptions | null | undefined,
  pick: Pick,
): Model | undefined {
  const models = options?.models ?? [];
  return (
    models.find((model) => model.id === pick.model && model.allowed) ??
    models.find((model) => model.is_default && model.allowed) ??
    models.find((model) => model.allowed)
  );
}

/** The efforts the pick's model offers, lowest first. */
export const effortsOf = (
  options: HarnessOptions | null | undefined,
  pick: Pick,
): SettingOption[] => modelOf(options, pick)?.efforts ?? [];

/**
 * Keeps only what the harness offers now: a remembered model it no longer
 * lists, an effort the model does not take, or a permission it does not let
 * ticketd choose falls back to the harness's own setting.
 */
export function offeredPick(
  options: HarnessOptions | null | undefined,
  pick: Pick,
): Pick {
  if (!options) return NO_PICK;
  const model = options.models.some(
    (item) => item.id === pick.model && item.allowed,
  )
    ? pick.model
    : null;
  const effort = effortsOf(options, { ...pick, model }).some(
    (item) => item.id === pick.effort && item.allowed,
  )
    ? pick.effort
    : null;
  const permission =
    options.permission?.changeable &&
    options.permission.options.some(
      (item) => item.id === pick.permission && item.allowed,
    )
      ? pick.permission
      : null;
  return { model, effort, permission };
}

/**
 * What New Chat starts with: exactly what its picker shows. A pick left unset
 * shows the harness's listed default, so that default is sent by id; leaving it
 * unset let the harness's own configuration choose something else (LIVE-7:
 * Codex listed GPT-6.1-Sol at Medium and its config ran GPT-6-Luna at Max). An
 * effort or permission stays unset only where the picker shows none chosen.
 */
export function startPick(
  options: HarnessOptions | null | undefined,
  pick: Pick,
): Pick {
  const offered = offeredPick(options, pick);
  const model = modelOf(options, offered);
  const effort =
    offered.effort ??
    model?.efforts.find((item) => item.is_default && item.allowed)?.id ??
    null;
  const permission = options?.permission?.changeable
    ? (offered.permission ??
      options.permission.options.find((item) => item.is_default && item.allowed)
        ?.id ??
      null)
    : null;
  return { model: model?.id ?? null, effort, permission };
}

/**
 * Resolves New Chat's active model catalog and effective pick from a
 * HarnessStore catalog snapshot. Non-sensitive cold-paint options (even when
 * `stale`) allow immediate non-blocking selection while live confirmation runs.
 */
export function resolveNewChatSelection({
  catalog,
  pick,
  usable,
  coldPending = false,
}: {
  catalog: SelectionCatalog | null | undefined;
  pick: Pick;
  usable: boolean;
  coldPending?: boolean;
}): NewChatSelection {
  if (!usable) {
    if (coldPending && catalog?.stale && catalog.options) {
      return {
        offered: catalog.options,
        optionsReady: false,
        loading: false,
        stale: true,
        pick: startPick(catalog.options, pick),
      };
    }
    return {
      offered: undefined,
      optionsReady: true,
      loading: false,
      stale: false,
      pick: NO_PICK,
    };
  }
  if (catalog?.options) {
    return {
      offered: catalog.options,
      optionsReady: true,
      loading: false,
      stale: catalog.stale,
      pick: startPick(catalog.options, pick),
    };
  }
  if (catalog?.phase === "done") {
    return {
      offered: undefined,
      optionsReady: true,
      loading: false,
      stale: catalog.stale,
      pick: NO_PICK,
    };
  }
  return {
    offered: undefined,
    optionsReady: false,
    loading: true,
    stale: false,
    pick: NO_PICK,
  };
}

/** What each Chat made in New Chat this run started with, for its triggers. */
const started = new Map<string, { options: HarnessOptions; pick: Pick }>();

/** Keeps a new Chat's start so its triggers show it until the session reports. */
export function rememberStart(
  chatId: string,
  options: HarnessOptions,
  pick: Pick,
) {
  started.set(chatId, { options, pick });
}

/** What New Chat started the Chat with, while the app has been open since. */
export const startOf = (chatId: string) => started.get(chatId);

const FOLDER_KEY = "ticketd.chat-folder";

/** The folder explicitly picked for the next New Chat. */
export function rememberedFolder(): string | null {
  try {
    return localStorage.getItem(FOLDER_KEY);
  } catch {
    return null;
  }
}

export function rememberFolderChoice(path: string | null) {
  try {
    if (path === null) localStorage.removeItem(FOLDER_KEY);
    else localStorage.setItem(FOLDER_KEY, path);
  } catch {
    // The current selection still applies when storage is unavailable.
  }
}

const FOLDERS_KEY = "ticketd.chat-folders";
const RECENT_FOLDERS = 5;

/** Folders New Chat started in on this computer, most recent first. */
export function recentFolders(): string[] {
  try {
    const parsed = z
      .array(z.string())
      .safeParse(JSON.parse(localStorage.getItem(FOLDERS_KEY) ?? "[]"));
    return parsed.success ? parsed.data.slice(0, RECENT_FOLDERS) : [];
  } catch {
    return [];
  }
}

/** Puts a folder first in New Chat's recent folders. A convenience only. */
export function rememberFolder(path: string) {
  try {
    localStorage.setItem(
      FOLDERS_KEY,
      JSON.stringify(
        [path, ...recentFolders().filter((item) => item !== path)].slice(
          0,
          RECENT_FOLDERS,
        ),
      ),
    );
  } catch {
    // Remembering is a convenience; the Chat still starts there.
  }
}

/** Choosing a model keeps the effort only when the new model takes it. */
export function withModel(
  options: HarnessOptions | null | undefined,
  pick: Pick,
  model: string,
): Pick {
  return offeredPick(options, { ...pick, model });
}

type ShortcutEntry = {
  active: boolean;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  triggerRef: RefObject<HTMLButtonElement | null>;
  onOpen: () => void;
};

const shortcutEntries: ShortcutEntry[] = [];
let shortcutListenerAttached = false;

function isVisibleElement(element: Element | null): boolean {
  if (!element || !element.isConnected) return false;
  if (element.closest('[hidden], [inert], [data-single="list"]')) return false;
  return getComputedStyle(element).visibility !== "hidden";
}

function handleShortcutKeyDown(event: globalThis.KeyboardEvent) {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.altKey ||
    event.repeat
  )
    return;
  if (
    !(event.metaKey || event.ctrlKey) ||
    !event.shiftKey ||
    event.key.toLowerCase() !== "m"
  ) {
    return;
  }
  const eligible = shortcutEntries.filter((entry) => {
    if (!entry.active) return false;
    return (
      isVisibleElement(entry.triggerRef.current) ||
      isVisibleElement(entry.inputRef.current)
    );
  });
  if (eligible.length === 0) return;

  const activeElement = document.activeElement;
  let chosen: ShortcutEntry | undefined;
  if (activeElement) {
    chosen = [...eligible].reverse().find((entry) => {
      const input = entry.inputRef.current;
      const trigger = entry.triggerRef.current;
      const form = input?.form ?? trigger?.closest("form");
      return (
        (trigger !== null && trigger.contains(activeElement)) ||
        (input !== null && input.contains(activeElement)) ||
        (form !== null && form !== undefined && form.contains(activeElement))
      );
    });
  }
  chosen ??= eligible[eligible.length - 1];
  if (!chosen) return;
  event.preventDefault();
  chosen.onOpen();
}

/**
 * Registers a picker for the single module-level Cmd/Ctrl+Shift+M listener.
 * The listener attaches while at least one picker is mounted and opens the
 * active visible picker containing focus (else the most recently mounted one).
 */
export function useHarnessPickerShortcut({
  active,
  inputRef,
  triggerRef,
  onOpen,
}: ShortcutEntry): void {
  const entryRef = useRef<ShortcutEntry>({
    active,
    inputRef,
    triggerRef,
    onOpen,
  });
  useEffect(() => {
    entryRef.current.active = active;
    entryRef.current.inputRef = inputRef;
    entryRef.current.triggerRef = triggerRef;
    entryRef.current.onOpen = onOpen;
  }, [active, inputRef, onOpen, triggerRef]);

  useEffect(() => {
    const entry = entryRef.current;
    shortcutEntries.push(entry);
    if (!shortcutListenerAttached) {
      document.addEventListener("keydown", handleShortcutKeyDown);
      shortcutListenerAttached = true;
    }
    return () => {
      const index = shortcutEntries.indexOf(entry);
      if (index !== -1) shortcutEntries.splice(index, 1);
      if (shortcutEntries.length === 0 && shortcutListenerAttached) {
        document.removeEventListener("keydown", handleShortcutKeyDown);
        shortcutListenerAttached = false;
      }
    };
  }, []);
}
