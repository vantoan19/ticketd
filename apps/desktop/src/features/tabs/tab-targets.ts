import { z } from "zod";
import type { PreviewTarget } from "@/features/attachments/use-attachment-preview";
import { attachmentSchema } from "@/lib/api/attachments";

/**
 * The tab shapes a Chat and a ticket/Plan share (ADR 0054 vocabulary):
 * `terminalId` is the stable device-local tab identity that persists across
 * relaunches, `liveTerminalId` is the backend PTY id for this process only,
 * and `cwd` is the folder the shell runs in.
 */
export type RecordTabFields = {
  kind: "record";
  recordKind: "ticket" | "plan" | "document" | "artifact";
  id: string;
  reference?: string | undefined;
  /** The Artifact version the tab shows; absent follows current. */
  version?: string | undefined;
};

export type TerminalTabTarget = {
  kind: "terminal";
  /** Stable device-local tab identity (persisted across relaunches). */
  terminalId: string;
  /** Live backend PTY id for the current process lifetime (never reattached from storage). */
  liveTerminalId?: string | undefined;
  /**
   * The PTY this tab last ran in, saved so a reloaded window reattaches to a
   * shell that is still alive instead of spawning a duplicate. Restore checks
   * it against the running terminals before trusting it.
   */
  lastTerminalId?: string | undefined;
  /** Explicit folder override picked via `Terminal in…`. */
  folderOverride?: string | undefined;
  cwd?: string | undefined;
  shellName?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
};

export type BrowserTabTarget = {
  kind: "browser";
  browserId: string;
  url: string;
};

let nextFallbackTabId = 0;

export function generateTabId(prefix: string): string {
  return typeof crypto !== "undefined" &&
    typeof crypto.randomUUID === "function"
    ? crypto.randomUUID()
    : `${prefix}-${Date.now()}-${++nextFallbackTabId}`;
}

/** Derives a concise tab label from a web URL, falling back to `"Browser"`. */
export function formatBrowserTabTitle(url?: string | null): string {
  const trimmed = url?.trim() ?? "";
  if (!trimmed) return "Browser";
  try {
    const parsed = new URL(trimmed);
    return parsed.host.replace(/^www\./i, "") || trimmed;
  } catch {
    return trimmed;
  }
}

/** Creates a fresh kept terminal tab target. */
export function createTerminalTarget(options?: {
  terminalId?: string | undefined;
  liveTerminalId?: string | undefined;
  folderOverride?: string | undefined;
  cwd?: string | undefined;
  title?: string | undefined;
  shellName?: string | undefined;
  hiddenFromAgents?: boolean | undefined;
}): TerminalTabTarget & { title: string } {
  return {
    kind: "terminal",
    terminalId: options?.terminalId ?? generateTabId("term"),
    title: options?.title ?? options?.shellName ?? "Terminal",
    ...(options?.liveTerminalId && { liveTerminalId: options.liveTerminalId }),
    ...(options?.folderOverride && { folderOverride: options.folderOverride }),
    ...(options?.cwd && { cwd: options.cwd }),
    ...(options?.shellName && { shellName: options.shellName }),
    ...(options?.hiddenFromAgents !== undefined && {
      hiddenFromAgents: options.hiddenFromAgents,
    }),
  };
}

/** Creates a fresh kept Browser tab target. */
export function createBrowserTarget(options?: {
  browserId?: string | undefined;
  url?: string | undefined;
  title?: string | undefined;
}): BrowserTabTarget & { title: string } {
  const url = options?.url?.trim() ?? "";
  return {
    kind: "browser",
    browserId: options?.browserId ?? generateTabId("browser"),
    url,
    title: options?.title?.trim() || formatBrowserTabTitle(url),
  };
}

// Persisted tabs are device-local and may be stale or hand-edited: an optional
// field of the wrong type is dropped rather than discarding the whole tab.
const optional = <T extends z.ZodType>(schema: T) =>
  schema.optional().catch(undefined);
const nonEmpty = z.string().min(1);
const title = z.string();

const previewTargetSchema: z.ZodType<PreviewTarget> = z.union([
  z.object({ uri: nonEmpty }),
  z.object({ id: nonEmpty, initial: optional(attachmentSchema) }),
]);

export const attachmentTabSchema = z.object({
  kind: z.literal("attachment"),
  title,
  target: previewTargetSchema,
});

export const recordTabSchema = z.object({
  kind: z.literal("record"),
  title,
  recordKind: z.enum(["ticket", "plan", "document", "artifact"]),
  id: nonEmpty,
  reference: optional(z.string()),
  version: optional(z.string()),
});

export const terminalTabSchema = z.object({
  kind: z.literal("terminal"),
  title,
  terminalId: nonEmpty,
  lastTerminalId: optional(z.string().min(1)),
  folderOverride: optional(z.string()),
  cwd: optional(z.string()),
  shellName: optional(z.string()),
  hiddenFromAgents: optional(z.boolean()),
});

export const browserTabSchema = z.object({
  kind: z.literal("browser"),
  title,
  browserId: nonEmpty,
  url: z.string(),
});

export const finiteNumber = optional(z.number().finite());

/** Parses one persisted entry with `schema`; `null` drops it. */
export function parsePersistedTab<T>(
  schema: z.ZodType<T>,
  raw: unknown,
): T | null {
  const parsed = schema.safeParse(raw);
  return parsed.success ? parsed.data : null;
}

const EDITABLE_SELECTOR =
  'input, textarea, select, [contenteditable]:not([contenteditable="false"])';

/** True when the event target is somewhere typing should not trigger panel shortcuts. */
export function isEditablePanelTarget(
  target: EventTarget | null,
  extraSelectors?: string,
): boolean {
  if (!(target instanceof Element)) return false;
  return Boolean(
    target.closest(
      extraSelectors
        ? `${EDITABLE_SELECTOR}, ${extraSelectors}`
        : EDITABLE_SELECTOR,
    ),
  );
}
