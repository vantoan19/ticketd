import { modifierKeyLabel } from "@/lib/platform";

/** The keys of a chord with ⌘ or Ctrl, as this device names them. */
export function chordKeys(key: string, shift = false): string[] {
  if (modifierKeyLabel() === "⌘") return [...(shift ? ["⇧"] : []), "⌘", key];
  return ["Ctrl", ...(shift ? ["Shift"] : []), key];
}

/** The same chord as one label, for a menu row. */
export const chord = (key: string) =>
  chordKeys(key).join(modifierKeyLabel() === "⌘" ? "" : "+");
