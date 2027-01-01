import { createContext } from "react";
import type { TabTarget } from "@/features/tabs/owner-tabs";

export type { ChatOutput } from "@/features/tabs/owner-tabs";

export const ActiveChatTabContext = createContext<string | null>(null);

export type OpenChatFile = (
  file: TabTarget,
  opener?: HTMLElement,
  messageFiles?: readonly TabTarget[],
  options?: { keep?: boolean },
) => void;

/** A file tab is titled with the file name; the full path lives in its tooltip. */
export function fileTabTitle(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}

export function openFileLineTarget(
  path: string,
  line: number | undefined,
  open: OpenChatFile | undefined,
  opener?: HTMLElement,
) {
  if (!open) return;
  const title = fileTabTitle(path);
  open(
    { kind: "file", title, path, ...(line !== undefined && { line }) },
    opener,
  );
}

export function turnChangesScope(
  turn: string | null | undefined,
  owner: string | null | undefined,
  fallback: string,
) {
  return JSON.stringify([owner ?? null, turn ?? fallback]);
}

export function turnChangesTarget(
  toolId: string,
  scope: string,
  path?: string,
): TabTarget {
  return {
    kind: "turn-changes",
    title: "Turn Changes",
    toolId,
    scope,
    ...(path !== undefined && { path }),
  };
}

export type InspectMode = "changes" | "preview" | "ticket" | "tasklog";

export function modeOfTab(tab: TabTarget | undefined): InspectMode {
  if (!tab) return "changes";
  if (tab.kind === "background-task") return "tasklog";
  return tab.kind === "diff" || tab.kind === "turn-changes"
    ? "changes"
    : "preview";
}

/** Focuses a file preview region when present, or falls back to the panel itself. */
export function focusChatFilePreview(panel: HTMLElement | null) {
  const selected =
    panel?.querySelector<HTMLElement>("[data-tab-stage-active]") ?? panel;
  const reader = selected?.querySelector<HTMLElement>(
    ".attachment-preview-stage",
  );
  if (!reader?.contains(document.activeElement)) {
    (reader ?? selected)?.focus({ preventScroll: true });
  }
}
