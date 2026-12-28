import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";

export type OwnerEndingAction = "archive" | "trash";

export function ownerKindNoun(kind: MainObjectOwner["kind"]): string {
  switch (kind) {
    case "chat":
      return "Chat";
    case "plan":
      return "Plan";
    case "ticket":
      return "ticket";
    case "board":
      return "board";
  }
}

export function ownerEndingDialogTitle(
  owner: MainObjectOwner,
  action: OwnerEndingAction,
): string {
  if (owner.kind === "ticket") {
    return action === "trash"
      ? `Move ${owner.id} to Trash?`
      : `Archive ${owner.id}?`;
  }
  const noun = ownerKindNoun(owner.kind);
  return action === "trash"
    ? `Move this ${noun} to Trash?`
    : `Archive this ${noun}?`;
}

export function ownerEndingPrimaryLabel(
  owner: MainObjectOwner,
  action: OwnerEndingAction,
): string {
  if (action === "trash") return "Move to Trash";
  if (owner.kind === "chat") return "Archive Chat";
  if (owner.kind === "plan") return "Archive Plan";
  return "Archive";
}

export function ownerEndingCalloutTitle(runningCount: number): string {
  return runningCount === 1
    ? "1 terminal is running"
    : `${runningCount} terminals are running`;
}

export function formatRunningTerminalNames(
  terminals: readonly Pick<TerminalInfo, "title" | "shell_name">[],
): string {
  const names = terminals.map(
    (terminal) =>
      terminal.title.trim() || terminal.shell_name.trim() || "Terminal",
  );
  if (names.length === 0) return "running terminals";
  if (names.length === 1) return names[0] ?? "Terminal";
  if (names.length === 2) return `${names[0]} and ${names[1]}`;
  if (names.length === 3) return `${names[0]}, ${names[1]}, and ${names[2]}`;
  const shown = names.slice(0, 3).join(", ");
  const rest = names.length - 3;
  return `${shown}, and ${rest === 1 ? "1 other" : `${rest} others`}`;
}

export function ownerEndingCalloutDescription(
  kind: MainObjectOwner["kind"],
  runningTerminals: readonly Pick<TerminalInfo, "title" | "shell_name">[],
  browserTabCount: number,
): string {
  const names = formatRunningTerminalNames(runningTerminals);
  if (browserTabCount <= 0) {
    return `This will stop ${names} for this ${ownerKindNoun(kind)}.`;
  }
  const browserClause =
    browserTabCount === 1
      ? "and close the Browser tab"
      : `and close ${browserTabCount} Browser tabs`;
  return `This will stop ${names} ${browserClause} for this ${ownerKindNoun(kind)}.`;
}
