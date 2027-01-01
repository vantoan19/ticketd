import { createContext } from "react";
import type { TabTarget } from "@/features/tabs/owner-tabs";
import type { LocalFilePreview } from "./client";

export type { ChatOutput } from "@/features/tabs/owner-tabs";

export const ActiveChatTabContext = createContext<string | null>(null);
export const CurrentFileOpener = createContext<OpenChatFile | undefined>(
  undefined,
);

export type OpenChatFile = (
  file: TabTarget,
  opener?: HTMLElement,
  messageFiles?: readonly TabTarget[],
  options?: { keep?: boolean; activation?: MouseEvent },
) => void;

/** A file tab is titled with the file name; the full path lives in its tooltip. */
export function fileTabTitle(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}

// Kept by tab spreads, omitted by JSON. Restoring a tab can only use the scoped reader.
export const clickedPreview = Symbol("clickedPreview");
export type ClickedResult = { value: LocalFilePreview } | { error: unknown };
export type WorkingFile = Extract<TabTarget, { kind: "file" }> & {
  [clickedPreview]?: {
    chatId: string;
    path: string;
    id: number;
  } & ClickedResult;
};

export function openFileLineTarget(
  path: string,
  line: number | undefined,
  open: OpenChatFile | undefined,
  opener?: HTMLElement,
  activation?: MouseEvent,
) {
  if (!open) return;
  const file: WorkingFile = {
    kind: "file",
    title: fileTabTitle(path),
    path,
    ...(line !== undefined && { line }),
  };
  if (activation?.isTrusted) open(file, opener, undefined, { activation });
  else open(file, opener);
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
