import { z } from "zod";
import {
  startDisplayRecording,
  takeDisplayPicture,
  type DisplayRecording,
} from "./display-capture";
import { invoke } from "@/lib/api/bridge-failure";
import { client as ticketClient, type Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import {
  noteTagsRead,
  type NoteTagChoice,
} from "@/features/whiteboards/note-tags";

export type CaptureKind = "note" | "ticket" | "document";

export const QuickCaptureSettingsSchema = z.object({
  trayEnabled: z.boolean(),
  keepInTrayOnClose: z.boolean(),
  shortcut: z.string().nullable(),
});
export type QuickCaptureSettings = z.infer<typeof QuickCaptureSettingsSchema>;

export const ShortcutStatusSchema = z.object({
  configured: z.string().nullable(),
  active: z.boolean(),
  error: z.string().nullable(),
});
export type ShortcutStatus = z.infer<typeof ShortcutStatusSchema>;

export const QuickCaptureContextSchema = z.object({
  activeProjectId: z.string().nullable(),
  uploadLimit: z.number(),
  interactiveCaptureSupported: z.boolean(),
  displayCaptureSupported: z.boolean(),
  platform: z.string(),
});
export type QuickCaptureContext = z.infer<typeof QuickCaptureContextSchema>;

export const QuickCaptureSubmitResultSchema = z.object({
  kind: z.enum(["note", "ticket", "document"]),
  reference: z.string().nullable(),
  documentId: z.string().nullable(),
  attachmentCount: z.number(),
  queuedForDrive: z.boolean(),
  warning: z.string().nullable().optional(),
});
export type QuickCaptureSubmitResult = z.infer<
  typeof QuickCaptureSubmitResultSchema
>;

export const QuickCaptureOpenEventSchema = z.object({
  seq: z.number().int().nonnegative().default(0),
  mode: z.enum(["note", "ticket", "document"]).nullable(),
  startScreenshot: z.boolean(),
  activeProjectId: z.string().nullable(),
});
export type QuickCaptureOpenEvent = z.infer<typeof QuickCaptureOpenEventSchema>;

export const ScreenCaptureResultSchema = z.discriminatedUnion("status", [
  z.object({
    status: z.literal("captured"),
    filename: z.string(),
    dataBase64: z.string(),
    byteSize: z.number(),
  }),
  z.object({ status: z.literal("cancelled") }),
  z.object({ status: z.literal("permission-denied") }),
  z.object({ status: z.literal("unsupported") }),
  z.object({ status: z.literal("failed"), message: z.string() }),
]);
export type ScreenCaptureResult = z.infer<typeof ScreenCaptureResultSchema>;

export const ScreenCapturePermissionSchema = z.object({
  supported: z.boolean(),
  status: z.enum(["granted", "denied", "unknown"]),
});
export type ScreenCapturePermission = z.infer<
  typeof ScreenCapturePermissionSchema
>;

export type StagedImagePayload = {
  id?: string;
  filename: string;
  dataBase64: string;
};

export type QuickCaptureSubmitInput = {
  kind: CaptureKind;
  title: string;
  body: string;
  projectId: string | null;
  planId: string | null;
  tags: string[];
  images: StagedImagePayload[];
  follow: boolean;
  openAfter: boolean;
  requestId: string;
};

export type QuickCaptureClient = {
  context: () => Promise<QuickCaptureContext>;
  takePendingOpen?: () => Promise<QuickCaptureOpenEvent | null>;
  projects: () => Promise<Project[]>;
  plans: () => Promise<Plan[]>;
  tags: () => Promise<string[]>;
  /** The Workspace's tags as a note sees them. */
  noteTags: () => Promise<NoteTagChoice[]>;
  submit: (input: QuickCaptureSubmitInput) => Promise<QuickCaptureSubmitResult>;
  hide: () => Promise<void>;
  setBlurGuard: (suppressed: boolean) => Promise<void>;
  resize: (height: number) => Promise<void>;
  captureScreenshot: () => Promise<ScreenCaptureResult>;
  /** A picture of the screen or window the person picks, or null if they pick none. */
  captureDisplay: () => Promise<File | null>;
  /** Records what the person picks until it is stopped or reaches the upload limit. */
  recordDisplay: (uploadLimit: number) => Promise<DisplayRecording | null>;
  screenCapturePermission: () => Promise<ScreenCapturePermission>;
  openScreenCaptureSettings: () => Promise<void>;
  settings: () => Promise<QuickCaptureSettings>;
  setSettings: (
    settings: QuickCaptureSettings,
  ) => Promise<QuickCaptureSettings>;
  shortcutStatus: () => Promise<ShortcutStatus>;
  setActiveProject: (projectId: string | null) => Promise<void>;
  notifyCreated: (title: string, body: string) => Promise<void>;
};

function hasTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Readies the native window for the web engine's screen capture, or puts it back. */
const setDisplayCapture = (stage: "idle" | "picking" | "recording") =>
  invoke<void>("quick_capture_set_display_capture", { stage });

export const defaultQuickCaptureClient: QuickCaptureClient = {
  async context() {
    const raw = await invoke<unknown>("quick_capture_context");
    return QuickCaptureContextSchema.parse(raw);
  },
  async takePendingOpen() {
    if (!hasTauri()) return null;
    const raw = await invoke<unknown>("quick_capture_take_pending_open");
    if (raw === null || raw === undefined) return null;
    const parsed = QuickCaptureOpenEventSchema.safeParse(raw);
    return parsed.success ? parsed.data : null;
  },
  projects: () => ticketClient.listProjects(),
  plans: () => ticketClient.listPlans(),
  tags: () => ticketClient.searchTags(""),
  noteTags: () => noteTagsRead.call(undefined),
  async submit(input) {
    const raw = await invoke<unknown>("quick_capture_submit", { input });
    return QuickCaptureSubmitResultSchema.parse(raw);
  },
  async hide() {
    if (!hasTauri()) return;
    await invoke<void>("quick_capture_hide");
  },
  async setBlurGuard(suppressed) {
    if (!hasTauri()) return;
    await invoke<void>("quick_capture_set_blur_guard", { suppressed });
  },
  async resize(height) {
    if (!hasTauri()) return;
    await invoke<void>("quick_capture_resize", { height });
  },
  async captureScreenshot() {
    if (!hasTauri()) return { status: "unsupported" };
    const raw = await invoke<unknown>("quick_capture_screenshot");
    return ScreenCaptureResultSchema.parse(raw);
  },
  async captureDisplay() {
    try {
      await setDisplayCapture("picking");
      return await takeDisplayPicture();
    } finally {
      await setDisplayCapture("idle");
    }
  },
  async recordDisplay(uploadLimit) {
    let recording: DisplayRecording | null = null;
    try {
      await setDisplayCapture("picking");
      recording = await startDisplayRecording(uploadLimit);
      if (!recording) {
        await setDisplayCapture("idle");
        return null;
      }
      await setDisplayCapture("recording");
    } catch (reason) {
      recording?.stop();
      await setDisplayCapture("idle");
      throw reason;
    }
    return {
      stop: recording.stop,
      finished: recording.finished.finally(() => setDisplayCapture("idle")),
    };
  },
  async screenCapturePermission() {
    if (!hasTauri()) return { supported: false, status: "unknown" };
    const raw = await invoke<unknown>("quick_capture_screen_permission");
    return ScreenCapturePermissionSchema.parse(raw);
  },
  async openScreenCaptureSettings() {
    if (!hasTauri()) return;
    await invoke<void>("quick_capture_open_screen_settings");
  },
  async settings() {
    if (!hasTauri()) {
      return {
        trayEnabled: true,
        keepInTrayOnClose: true,
        shortcut: "Alt+Shift+T",
      };
    }
    const raw = await invoke<unknown>("quick_capture_settings");
    return QuickCaptureSettingsSchema.parse(raw);
  },
  async setSettings(settings) {
    if (!hasTauri()) return settings;
    const raw = await invoke<unknown>("set_quick_capture_settings", {
      settings,
    });
    return QuickCaptureSettingsSchema.parse(raw);
  },
  async shortcutStatus() {
    if (!hasTauri()) {
      return { configured: "Alt+Shift+T", active: false, error: null };
    }
    const raw = await invoke<unknown>("quick_capture_shortcut_status");
    return ShortcutStatusSchema.parse(raw);
  },
  async setActiveProject(projectId) {
    if (!hasTauri()) return;
    await invoke<void>("set_active_project_context", { projectId }).catch(
      () => {},
    );
  },
  async notifyCreated(title, body) {
    if (!hasTauri()) return;
    try {
      const { sendNotification } =
        await import("@tauri-apps/plugin-notification");
      sendNotification({ title, body });
    } catch {
      // Notifications are best-effort; creation already succeeded.
    }
  },
};

/** Reads a browser File/Blob into base64 without the `data:*;base64,` prefix. */
export async function readFileAsBase64(file: Blob): Promise<string> {
  const buffer = await file.arrayBuffer();
  const bytes = new Uint8Array(buffer);
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/** Formats a byte count cleanly for thumbnail captions. */
export function formatByteSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** Formats a stored shortcut accelerator into keycap tokens for the current platform. */
export function shortcutTokens(shortcut: string, macos: boolean): string[] {
  return shortcut
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean)
    .map((token) => {
      const lower = token.toLowerCase();
      if (macos) {
        if (lower === "alt" || lower === "option") return "⌥";
        if (lower === "shift") return "⇧";
        if (lower === "ctrl" || lower === "control") return "⌃";
        if (
          lower === "cmd" ||
          lower === "command" ||
          lower === "super" ||
          lower === "meta" ||
          lower === "cmdorctrl" ||
          lower === "commandorcontrol"
        )
          return "⌘";
      }
      if (lower === "space") return "Space";
      return token.length === 1 ? token.toUpperCase() : token;
    });
}
