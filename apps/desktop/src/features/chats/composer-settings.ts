import { useMemo, useRef, type RefObject } from "react";
import type {
  ChatState,
  HarnessSetting,
  SettingChange,
  SettingOption,
} from "@/features/chats/client";
import type { ComposerCommand } from "@/features/chats/ComposerField";

/** The wording and arithmetic behind the composer's harness triggers (#368). */
export type Setting = "model" | "effort" | "permission";

export type PickerOpeners = {
  model: RefObject<(() => void) | null>;
  permission: RefObject<(() => void) | null>;
};

/** Codex's app-server leaves these commands to its client. */
export function useCodexCommands(
  codex: boolean,
  canChangePermissions: boolean,
) {
  const model = useRef<() => void>(null);
  const permission = useRef<() => void>(null);
  const commands = useMemo<ComposerCommand[] | undefined>(() => {
    if (!codex) return undefined;
    const chooseModel = {
      name: "model",
      description: "Choose a model and reasoning effort",
      run: () => model.current?.(),
    };
    const choosePermissions = {
      name: "permissions",
      description: "Choose what Codex can do",
      run: () => permission.current?.(),
    };
    return canChangePermissions
      ? [chooseModel, choosePermissions]
      : [chooseModel];
  }, [codex, canChangePermissions]);
  return { commands, openers: { model, permission } };
}

/** The effort that reads as the most, with no bars of its own in the menu. */
const MAX = "max";

/**
 * How many bars an effort draws and how many are filled: up to four, rising
 * with the harness's own order of efforts. Max fills them all in the trigger
 * and has an empty slot in the menu (`null`), so the words line up.
 */
export function effortBars(
  options: readonly { id: string }[],
  id: string | null | undefined,
  inMenu = false,
): { count: number; filled: number } | null {
  const ranked = options.filter((option) => option.id !== MAX);
  const count = Math.min(ranked.length, 4);
  if (count === 0 || !id) return null;
  if (id === MAX) return inMenu ? null : { count, filled: count };
  const index = ranked.findIndex((option) => option.id === id);
  if (index < 0) return null;
  return { count, filled: Math.ceil(((index + 1) * count) / ranked.length) };
}

export const labelOf = (
  setting: HarnessSetting | null | undefined,
  id?: string | null,
) => setting?.options.find((option) => option.id === id)?.label ?? id ?? "";

/** The provider's model ID, for matching model-scoped usage windows. */
export const resolvedModel = (
  options: readonly SettingOption[] | undefined,
  id: string | null | undefined,
) => options?.find((option) => option.id === id)?.resolved ?? id ?? null;

/** The current value, else the harness's default. */
export const currentOf = (setting: HarnessSetting) =>
  setting.current ??
  setting.options.find((option) => option.is_default)?.id ??
  null;

/** A change was sent and the harness has not answered it yet: the spinner. */
export const changePending = (setting: HarnessSetting | null | undefined) =>
  setting?.change?.state === "sent";

/** A change held for the turn's end: the trigger shows it, from the next message. */
export const changeHeld = (setting: HarnessSetting | null | undefined) =>
  setting?.change?.state === "held";

/** The value a trigger shows: a held change's, else the one in effect. */
export const shownOf = (setting: HarnessSetting) =>
  changeHeld(setting) ? (setting.change?.value ?? null) : currentOf(setting);

/**
 * A change the person asked for in this view, and what the host first said.
 * `label` is the choice's name when asked, for when the options are gone.
 */
export type AskedChange = {
  setting: Setting;
  outcome: SettingChange;
  label?: string;
};

/**
 * The one line a refused or unconfirmed change leaves at the top of the dock;
 * the trigger keeps the value in effect. Said only for a change asked for in
 * this view, as the host last reports it (a held change settles later).
 */
export function settingLine(
  chat: ChatState,
  asked: AskedChange | null,
): string | null {
  if (!asked) return null;
  const harness = chat.harness.name;
  const setting = chat.settings?.[asked.setting];
  const outcome =
    setting?.change?.value === asked.outcome.value
      ? setting.change
      : asked.outcome;
  const listed = setting?.options.some((option) => option.id === outcome.value);
  const wanted = listed
    ? labelOf(setting, outcome.value)
    : (asked.label ?? outcome.value);
  const reason = outcome.reason?.replace(/\.$/, "");
  switch (outcome.state) {
    case "refused":
      return reason
        ? `${harness} didn't switch to ${wanted}: ${reason}.`
        : `${harness} didn't switch to ${wanted}.`;
    case "unsupported":
      return `${harness} can't switch to ${wanted} in this session.`;
    case "unconfirmed": {
      const kept = setting ? labelOf(setting, currentOf(setting)) : "";
      return kept
        ? `${wanted} not confirmed. ${harness} may still be using ${kept}.`
        : `${wanted} not confirmed.`;
    }
    default:
      return null;
  }
}
