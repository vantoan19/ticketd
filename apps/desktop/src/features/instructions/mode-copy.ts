export const instructionModes = [
  {
    value: "append",
    label: "Add to Workspace",
    state: "Adds to Workspace",
    description: "Shown after Workspace instructions",
  },
  {
    value: "replace",
    label: "Replace Workspace",
    state: "Replaces Workspace",
    description: "Used instead of Workspace instructions",
  },
] as const;

export function instructionModeCopy(mode: "append" | "replace") {
  return mode === "replace" ? instructionModes[1] : instructionModes[0];
}
