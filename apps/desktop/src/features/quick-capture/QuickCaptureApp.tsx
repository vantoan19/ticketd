import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type KeyboardEvent,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { StatusDot } from "@/components/ui/status-dot";
import { useContextMenuGuard } from "@/app/use-context-menu-guard";
import { DraftPropertyPicker } from "@/features/tickets/DraftPropertyPicker";
import { useTextareaHash } from "@/features/whiteboards/use-hash-tags";
import type { NoteTagChoice } from "@/features/whiteboards/note-tags";
import type { Project } from "@/lib/api/client";
import { describeFailure, failureText } from "@/lib/api/describe-failure";
import type { Plan } from "@/lib/api/plans";
import { loadPreferences } from "@/lib/preferences";
import { useWaitingDelay } from "@/lib/waiting";
import {
  defaultQuickCaptureClient,
  formatByteSize,
  QuickCaptureOpenEventSchema,
  readFileAsBase64,
  type CaptureKind,
  type QuickCaptureClient,
  type QuickCaptureOpenEvent,
} from "./client";
import type { DisplayRecording } from "./display-capture";
import { RecordingBar } from "./RecordingBar";
import "./quick-capture.css";

/** An image, or a recording, which previews from an object URL. */
type StagedImage = {
  id: string;
  filename: string;
  mimeType: string;
  dataBase64: string;
  previewUrl: string;
  byteSize: number;
};

const isVideo = (file: { mimeType: string }) =>
  file.mimeType.startsWith("video/");

const VIDEO_TYPES: Record<string, string> = {
  mp4: "video/mp4",
  m4v: "video/mp4",
  mov: "video/quicktime",
  webm: "video/webm",
};

/**
 * The image or video type of a file, or null when it is neither. A video goes by
 * its extension, as the saved file does: other kinds could not be played.
 */
function mediaType(file: File): string | null {
  if (file.type.startsWith("image/")) return file.type;
  const extension = /\.(\w+)$/.exec(file.name)?.[1]?.toLowerCase() ?? "";
  if (/^(png|jpe?g|webp|gif|bmp|avif)$/.test(extension)) return "image/png";
  return VIDEO_TYPES[extension] ?? null;
}

/** "2 images", or "2 files" once a recording is among them. */
function countWords(files: StagedImage[]): string {
  const noun = files.some(isVideo) ? "file" : "image";
  return `${files.length} ${noun}${files.length === 1 ? "" : "s"}`;
}

/**
 * The page's own capture says in plain words what stopped it. The web engine's
 * errors do not, so they are said for it.
 */
function captureFailure(reason: unknown, action: string): string {
  const { title, sentence } = describeFailure(
    reason instanceof DOMException
      ? new Error("The system could not start the capture. Your draft is kept.")
      : reason,
    action,
    { readable: true },
  );
  return `${title}. ${sentence}`;
}

/**
 * A staged recording's first frame. The words lie under it, so they show
 * whenever the engine draws none, whatever the reason.
 */
function VideoThumbnail({ src }: { src: string }) {
  // Held back, so a video that is still loading does not flash the words.
  const waited = useWaitingDelay(true);
  return (
    <>
      {waited && <span className="qc-file-preview-none">No preview</span>}
      <video
        // WebKit draws no frame until it has loaded data and been asked for a time.
        src={`${src}#t=0.001`}
        className="qc-file-preview-img"
        preload="auto"
        muted
      />
    </>
  );
}

function syncDocumentTheme() {
  const { theme } = loadPreferences();
  const dark =
    theme === "dark" ||
    (theme !== "light" &&
      window.matchMedia("(prefers-color-scheme: dark)").matches);
  const root = document.documentElement;
  root.dataset.theme = dark ? "dark" : "light";
  root.classList.toggle("dark", dark);
  root.style.colorScheme = dark ? "dark" : "light";
}

function isMacPlatform(platform: string): boolean {
  return platform === "macos" || /mac/i.test(navigator.platform);
}

export function QuickCaptureApp({
  client = defaultQuickCaptureClient,
}: {
  client?: QuickCaptureClient;
}) {
  const [mode, setMode] = useState<CaptureKind>("note");
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [projectId, setProjectId] = useState<string>("");
  const projectTouchedRef = useRef(false);
  const [planId, setPlanId] = useState<string>("");
  const [tags, setTags] = useState<string[]>([]);
  const [images, setImages] = useState<StagedImage[]>([]);
  const [pendingReads, setPendingReads] = useState(0);
  const [previewImage, setPreviewImage] = useState<StagedImage | null>(null);
  const [dragOver, setDragOver] = useState(false);

  const [projects, setProjects] = useState<Project[]>([]);
  const [plans, setPlans] = useState<Plan[]>([]);
  const [tagVocabulary, setTagVocabulary] = useState<string[]>([]);
  const [uploadLimit, setUploadLimit] = useState<number>(100 * 1024 * 1024);
  const [interactiveCapture, setInteractiveCapture] = useState(false);
  const [displayCapture, setDisplayCapture] = useState(false);
  const [platform, setPlatform] = useState<string>("macos");

  const [kept, setKept] = useState(false);
  const [captureNotice, setCaptureNotice] = useState<
    | "permission-denied"
    | "cancelled"
    | "nothing-picked"
    | "recording-limit"
    | null
  >(null);
  const [recording, setRecording] = useState<DisplayRecording | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [capturing, setCapturing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestIdRef = useRef<string | null>(null);
  const submittedFingerprintRef = useRef<string | null>(null);
  const draftGenerationRef = useRef(0);
  const lastOpenSeqRef = useRef(0);
  const submitLockRef = useRef(false);
  // What an open intent needs to know about the draft it arrives at.
  const draftRef = useRef<{
    switchMode: (next: CaptureKind) => void;
    dirty: boolean;
  }>({ switchMode: setMode, dirty: false });

  const rootRef = useRef<HTMLDivElement>(null);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [noteTags, setNoteTags] = useState<NoteTagChoice[]>([]);
  // A group's value, such as a Type, is never put on a note.
  const grouped = (tag: string) =>
    noteTags.some((choice) => choice.grouped && choice.name === tag);
  const chosenTags =
    mode === "note" ? tags.filter((tag) => !grouped(tag)) : tags;
  const hash = useTextareaHash(bodyRef, {
    known: noteTags,
    value: body,
    tags: chosenTags,
    change: (patch) => {
      if (patch.text !== undefined) setBody(patch.text);
      if (patch.tags) setTags(patch.tags);
    },
  });

  const macos = isMacPlatform(platform);

  const refreshMetadata = useCallback(
    async (overrideActiveProject?: string | null) => {
      const [ctx, nextProjects, nextPlans, nextTags] = await Promise.all([
        client.context().catch(() => null),
        client.projects().catch(() => [] as Project[]),
        client.plans().catch(() => [] as Plan[]),
        client.tags().catch(() => [] as string[]),
      ]);
      void client
        .noteTags()
        .catch(() => [])
        .then(setNoteTags);
      setProjects(nextProjects.filter((p) => !p.archived));
      setPlans(nextPlans.filter((p) => !p.archived));
      setTagVocabulary(nextTags);
      if (ctx) {
        setUploadLimit(ctx.uploadLimit);
        setInteractiveCapture(ctx.interactiveCaptureSupported);
        setDisplayCapture(ctx.displayCaptureSupported);
        setPlatform(ctx.platform);
      }
      const activeProject =
        overrideActiveProject !== undefined
          ? overrideActiveProject
          : (ctx?.activeProjectId ?? null);
      if (!projectTouchedRef.current) {
        const valid = nextProjects.find(
          (p) => p.id === activeProject && !p.archived,
        );
        setProjectId(valid ? valid.id : "");
      }
    },
    [client],
  );

  useEffect(() => {
    let live = true;
    void Promise.all([
      client.context().catch(() => null),
      client.projects().catch(() => [] as Project[]),
      client.plans().catch(() => [] as Plan[]),
      client.tags().catch(() => [] as string[]),
    ]).then(([ctx, nextProjects, nextPlans, nextTags]) => {
      if (!live) return;
      setProjects(nextProjects.filter((p) => !p.archived));
      setPlans(nextPlans.filter((p) => !p.archived));
      setTagVocabulary(nextTags);
      if (ctx) {
        setUploadLimit(ctx.uploadLimit);
        setInteractiveCapture(ctx.interactiveCaptureSupported);
        setDisplayCapture(ctx.displayCaptureSupported);
        setPlatform(ctx.platform);
      }
      void client
        .noteTags()
        .catch(() => [])
        .then((next) => live && setNoteTags(next));
      if (!projectTouchedRef.current) {
        const valid = nextProjects.find(
          (p) => p.id === (ctx?.activeProjectId ?? null) && !p.archived,
        );
        setProjectId(valid ? valid.id : "");
      }
    });
    return () => {
      live = false;
    };
  }, [client]);

  // Keep theme in sync when changed in the main window.
  useEffect(() => {
    syncDocumentTheme();
    const onStorage = () => syncDocumentTheme();
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  // Let go of a recording once nothing previews it.
  const previewUrlsRef = useRef<string[]>([]);
  useEffect(() => {
    const live = images.map((image) => image.previewUrl);
    for (const url of previewUrlsRef.current)
      if (url.startsWith("blob:") && !live.includes(url))
        URL.revokeObjectURL(url);
    previewUrlsRef.current = live;
  }, [images]);

  // Auto-grow body textarea height.
  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    const min = mode === "note" ? 112 : 60;
    el.style.height = "auto";
    el.style.height = `${Math.min(180, Math.max(min, el.scrollHeight))}px`;
  }, [body, mode]);

  /** A note has no title field: its text is where writing starts. */
  const [focusRequest, setFocusRequest] = useState(0);
  const focusEntry = useCallback(() => setFocusRequest((n) => n + 1), []);
  // After the render that shows the type asked for, so the field is its own.
  useEffect(() => {
    if (!focusRequest) return;
    const timer = window.setTimeout(() => {
      (titleRef.current ?? bodyRef.current)?.focus();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [focusRequest]);

  // Reloading the page would lose the draft and its recordings.
  useEffect(() => {
    const keep = (event: globalThis.KeyboardEvent) => {
      const mod = event.ctrlKey || event.metaKey;
      if (event.key === "F5" || (mod && event.key.toLowerCase() === "r"))
        event.preventDefault();
    };
    window.addEventListener("keydown", keep, true);
    return () => window.removeEventListener("keydown", keep, true);
  }, []);
  // The engine's own menu offers Refresh too. Text fields keep theirs.
  useContextMenuGuard();

  // Dynamically resize the frameless native window to fit content cleanly.
  useEffect(() => {
    const node = rootRef.current;
    const scroller = scrollerRef.current;
    const content = contentRef.current;
    if (!node || !scroller || !content || typeof ResizeObserver === "undefined")
      return;
    let lastHeight = 0;
    const report = () => {
      // The visible body stops growing at the window edge; measure its full content.
      const height = Math.ceil(
        node.getBoundingClientRect().height -
          scroller.getBoundingClientRect().height +
          content.getBoundingClientRect().height,
      );
      if (height <= 0 || height === lastHeight) return;
      lastHeight = height;
      void client.resize(height);
    };
    const observer = new ResizeObserver(report);
    observer.observe(node);
    observer.observe(content);
    report();
    return () => observer.disconnect();
  }, [client]);

  const stageFiles = useCallback(
    async (files: Iterable<File>) => {
      if (submitLockRef.current || submitting) return;
      const list = Array.from(files).filter((file) => mediaType(file));
      if (list.length === 0) return;

      for (const file of list) {
        if (file.size > uploadLimit) {
          setError(
            `${file.name || "Image"} exceeds the ${formatByteSize(uploadLimit)} Workspace upload limit.`,
          );
          return;
        }
      }

      const generation = draftGenerationRef.current;
      setError(null);
      setPendingReads((count) => count + 1);
      try {
        const additions: StagedImage[] = [];
        for (const file of list) {
          const dataBase64 = await readFileAsBase64(file);
          if (draftGenerationRef.current !== generation) return;
          const mimeType = mediaType(file) ?? "image/png";
          const filename =
            file.name && file.name.trim().length > 0
              ? file.name
              : `pasted-image-${Date.now()}.png`;
          additions.push({
            id: crypto.randomUUID(),
            filename,
            mimeType,
            dataBase64,
            previewUrl: mimeType.startsWith("video/")
              ? URL.createObjectURL(file)
              : `data:${mimeType};base64,${dataBase64}`,
            byteSize: file.size,
          });
        }
        if (draftGenerationRef.current !== generation) return;
        setImages((prev) => [...prev, ...additions]);
      } catch (reason) {
        if (draftGenerationRef.current === generation) {
          setError(failureText(reason, "read file"));
        }
      } finally {
        setPendingReads((count) => Math.max(0, count - 1));
      }
    },
    [submitting, uploadLimit],
  );

  const runScreenshot = useCallback(async () => {
    if (capturing || submitting) return;
    const generation = draftGenerationRef.current;
    setError(null);
    setCaptureNotice(null);
    setCapturing(true);
    try {
      if (displayCapture) {
        const picture = await client.captureDisplay();
        if (draftGenerationRef.current !== generation) return;
        if (picture) await stageFiles([picture]);
        else setCaptureNotice("nothing-picked");
        return;
      }
      const result = await client.captureScreenshot();
      if (draftGenerationRef.current !== generation) return;
      if (result.status === "captured") {
        setImages((prev) => [
          ...prev,
          {
            id: crypto.randomUUID(),
            filename: result.filename,
            mimeType: "image/png",
            dataBase64: result.dataBase64,
            previewUrl: `data:image/png;base64,${result.dataBase64}`,
            byteSize: result.byteSize,
          },
        ]);
      } else if (
        result.status === "permission-denied" ||
        result.status === "cancelled"
      ) {
        setCaptureNotice(result.status);
      } else if (result.status === "failed") {
        setError(result.message);
      }
    } catch (reason) {
      if (draftGenerationRef.current === generation) {
        const say = displayCapture ? captureFailure : failureText;
        setError(say(reason, "capture screenshot"));
      }
    } finally {
      setCapturing(false);
      focusEntry();
    }
  }, [capturing, client, displayCapture, focusEntry, stageFiles, submitting]);

  const runRecording = async () => {
    if (capturing || submitting) return;
    setError(null);
    setCaptureNotice(null);
    setCapturing(true);
    try {
      const started = await client.recordDisplay(uploadLimit);
      if (!started) {
        setCaptureNotice("nothing-picked");
        return;
      }
      setRecording(started);
      const { file, reachedLimit } = await started.finished;
      setRecording(null);
      await stageFiles([file]);
      if (reachedLimit) setCaptureNotice("recording-limit");
    } catch (reason) {
      setError(captureFailure(reason, "record the screen"));
    } finally {
      setRecording(null);
      setCapturing(false);
      focusEntry();
    }
  };

  // Between a note and the other types, the first line is the title.
  const switchMode = (next: CaptureKind) => {
    if (next === mode) return;
    if (mode === "note") {
      const end = body.indexOf("\n");
      setTitle((end < 0 ? body : body.slice(0, end)).trim());
      setBody(end < 0 ? "" : body.slice(end + 1));
    } else if (next === "note") {
      if (title) setBody(body ? `${title}\n${body}` : title);
      setTitle("");
    }
    setMode(next);
  };

  const applyOpenIntent = useCallback(
    (payload: QuickCaptureOpenEvent) => {
      if (payload.seq > 0 && payload.seq <= lastOpenSeqRef.current) return;
      if (payload.seq > 0) lastOpenSeqRef.current = payload.seq;
      syncDocumentTheme();
      // A named type wins; a kept draft comes back as it was; else a note.
      const { switchMode, dirty } = draftRef.current;
      if (payload.mode) switchMode(payload.mode);
      else if (!dirty) switchMode("note");
      setKept(dirty);
      void refreshMetadata(payload.activeProjectId);
      if (payload.startScreenshot) {
        void runScreenshot();
      } else {
        focusEntry();
      }
    },
    [focusEntry, refreshMetadata, runScreenshot],
  );

  // Listen for tray / hotkey open events and pull any pending first-open intent on mount.
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    let stop: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<unknown>("ticketd://quick-capture-open", (ev) => {
          if (!active) return;
          const parsed = QuickCaptureOpenEventSchema.safeParse(ev.payload);
          if (!parsed.success) return;
          applyOpenIntent(parsed.data);
        }),
      )
      .then((unlisten) => {
        if (!active) {
          unlisten();
          return;
        }
        stop = unlisten;
        void client.takePendingOpen?.().then((pending) => {
          if (active && pending) applyOpenIntent(pending);
        });
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, [applyOpenIntent, client]);

  const isDirty = Boolean(
    title.trim().length > 0 || body.trim().length > 0 || images.length > 0,
  );
  useEffect(() => {
    draftRef.current = { switchMode, dirty: isDirty };
  });
  const canSubmit =
    !submitting &&
    !capturing &&
    pendingReads === 0 &&
    (mode === "ticket"
      ? title.trim().length > 0
      : title.trim().length > 0 || body.trim().length > 0 || images.length > 0);

  const resetDraft = useCallback(() => {
    if (submitting || pendingReads > 0) return;
    draftGenerationRef.current += 1;
    projectTouchedRef.current = false;
    setTitle("");
    setBody("");
    setImages([]);
    setTags([]);
    setPlanId("");
    setError(null);
    setCaptureNotice(null);
    setPreviewImage(null);
    setKept(false);
    requestIdRef.current = null;
    submittedFingerprintRef.current = null;
    focusEntry();
  }, [focusEntry, pendingReads, submitting]);

  // Hiding keeps the draft, and the window says so when it is back.
  const hide = () => {
    setKept(true);
    void client.hide();
  };

  const submit = useCallback(
    async (openAfter: boolean) => {
      if (!canSubmit || submitLockRef.current) return;
      submitLockRef.current = true;
      setSubmitting(true);
      setError(null);
      const payload = {
        kind: mode,
        title: title.trim(),
        body,
        projectId: mode === "ticket" && projectId ? projectId : null,
        planId: mode !== "note" && planId ? planId : null,
        tags: chosenTags,
        images: images.map((img) => ({
          id: img.id,
          filename: img.filename,
          dataBase64: img.dataBase64,
        })),
      };
      const fingerprint = JSON.stringify({
        kind: payload.kind,
        title: payload.title,
        body: payload.body,
        projectId: payload.projectId,
        planId: payload.planId,
        tags: payload.tags,
        imageIds: payload.images.map((img) => img.id),
      });
      // Reuse the same request ID when retrying the identical payload; rotate it when the
      // user edits the draft after an error while keeping per-image IDs stable.
      const requestId =
        requestIdRef.current && submittedFingerprintRef.current === fingerprint
          ? requestIdRef.current
          : crypto.randomUUID();
      requestIdRef.current = requestId;
      submittedFingerprintRef.current = fingerprint;
      try {
        const result = await client.submit({
          ...payload,
          follow: loadPreferences().followCreated,
          openAfter,
          requestId,
        });

        const heading =
          result.kind === "ticket"
            ? `Created ${result.reference ?? "ticket"}`
            : "Created Document";
        const detail = result.warning
          ? result.warning
          : result.attachmentCount > 0
            ? result.queuedForDrive
              ? `${countWords(images)} saved locally and queued for Google Drive.`
              : `${countWords(images)} attached.`
            : title.trim() || "Saved to your Workspace.";

        // The desktop says a note was saved, so its click can open it.
        if (!openAfter && result.kind !== "note") {
          void client.notifyCreated(heading, detail);
        }

        // Clear in-session draft after confirmed creation.
        draftGenerationRef.current += 1;
        projectTouchedRef.current = false;
        setTitle("");
        setBody("");
        setImages([]);
        setTags([]);
        setPlanId("");
        setCaptureNotice(null);
        setPreviewImage(null);
        setKept(false);
        requestIdRef.current = null;
        submittedFingerprintRef.current = null;
      } catch (reason) {
        setError(
          failureText(reason, mode === "note" ? "save note" : `create ${mode}`),
        );
      } finally {
        setSubmitting(false);
        submitLockRef.current = false;
      }
    },
    [
      body,
      canSubmit,
      chosenTags,
      client,
      images,
      mode,
      planId,
      projectId,
      title,
    ],
  );

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing) return;
    // Escape would hide the recording bar, and Stop with it.
    if (previewImage || recording) {
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      hide();
      return;
    }
    const mod = macos ? event.metaKey : event.ctrlKey;
    const numbered =
      mod && (["note", "ticket", "document"] as const)[Number(event.key) - 1];
    if (numbered) {
      event.preventDefault();
      switchMode(numbered);
      focusEntry();
      return;
    }
    if (mod && event.key === "Enter") {
      event.preventDefault();
      void submit(event.shiftKey);
    }
  };

  const handlePaste = (event: ClipboardEvent<HTMLDivElement>) => {
    if (submitting || submitLockRef.current) return;
    const items = event.clipboardData?.items;
    if (!items) return;
    const pastedImages: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === "file" && item.type.startsWith("image/")) {
        const file = item.getAsFile();
        if (file) pastedImages.push(file);
      }
    }
    if (pastedImages.length > 0) {
      event.preventDefault();
      void stageFiles(pastedImages);
    }
  };

  const handleDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setDragOver(false);
    if (submitting || submitLockRef.current) return;
    if (event.dataTransfer.files.length > 0) {
      void stageFiles(event.dataTransfer.files);
    }
  };

  const handleAttachClick = () => {
    void client.setBlurGuard(true);
    const input = fileInputRef.current;
    if (!input) {
      void client.setBlurGuard(false);
      return;
    }
    const release = () => {
      void client.setBlurGuard(false);
      input.removeEventListener("cancel", release);
    };
    input.addEventListener("cancel", release, { once: true });
    input.click();
  };

  const projectOptions = useMemo(
    () => [
      ...projects.map((project) => ({
        value: project.id,
        label: project.name,
        icon: <DesktopIcon name="Folder" size={14} />,
      })),
      { value: "", label: "No project" },
    ],
    [projects],
  );

  const planOptions = useMemo(
    () => [
      ...plans.map((plan) => ({
        value: plan.id,
        label: plan.name,
        icon: <DesktopIcon name="Layers" size={14} />,
      })),
      { value: "", label: "No Plan" },
    ],
    [plans],
  );

  const tagOptions = useMemo(() => {
    const seen = new Set<string>();
    const combined: string[] = [];
    for (const value of [...tags, ...tagVocabulary]) {
      const lower = value.toLowerCase();
      if (!seen.has(lower)) {
        seen.add(lower);
        combined.push(value);
      }
    }
    return combined.map((value) => ({ value, label: value }));
  }, [tags, tagVocabulary]);

  const toggleTag = (tag: string) => {
    const lower = tag.toLowerCase();
    setTags((prev) =>
      prev.some((existing) => existing.toLowerCase() === lower)
        ? prev.filter((existing) => existing.toLowerCase() !== lower)
        : [...prev, tag],
    );
  };

  const selectedProjectName =
    projects.find((project) => project.id === projectId)?.name ?? "No project";
  const selectedPlanName =
    plans.find((plan) => plan.id === planId)?.name ?? "No Plan";

  return (
    <div
      ref={rootRef}
      className="qc-root"
      // The draft stays mounted behind the recording bar.
      data-recording={recording ? "" : undefined}
      data-picking={displayCapture && capturing ? "" : undefined}
      onKeyDown={handleKeyDown}
      onPaste={handlePaste}
      onDragOver={(event) => {
        event.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={handleDrop}
    >
      {recording && <RecordingBar onStop={recording.stop} />}
      <header className="qc-header" data-tauri-drag-region="">
        <SegmentedControl<CaptureKind>
          aria-label="Capture type"
          value={mode}
          onValueChange={switchMode}
          options={[
            { value: "note", label: "Note" },
            { value: "ticket", label: "Ticket" },
            { value: "document", label: "Document" },
          ]}
        />
        <div className="qc-header-right">
          {kept && isDirty && (
            <span className="qc-draft-note">
              Draft kept ·{" "}
              <Button
                type="button"
                variant="link"
                size="inline"
                disabled={submitting || pendingReads > 0}
                onClick={resetDraft}
              >
                Discard
              </Button>
            </span>
          )}
          <IconButton
            type="button"
            variant="ghost"
            size="icon-compact"
            label="Hide Quick Capture"
            onClick={hide}
          >
            <DesktopIcon name="X" size={16} />
          </IconButton>
        </div>
      </header>

      <div ref={scrollerRef} className="qc-content-scroll">
        <div
          ref={contentRef}
          className={`qc-content${dragOver ? " qc-drop-active" : ""}`}
        >
          {mode !== "note" && (
            <input
              ref={titleRef}
              type="text"
              className="qc-title-input"
              aria-label={mode === "ticket" ? "Ticket title" : "Document title"}
              placeholder={
                mode === "ticket" ? "Ticket title" : "Document title"
              }
              value={title}
              disabled={submitting}
              onChange={(event) => setTitle(event.target.value)}
            />
          )}

          <textarea
            ref={bodyRef}
            className={
              mode === "note" ? "qc-body-input qc-note-input" : "qc-body-input"
            }
            aria-label={mode === "note" ? "Note" : "Notes"}
            placeholder={
              mode === "note"
                ? "What’s on your mind?"
                : "Add Markdown notes or paste a screenshot."
            }
            rows={3}
            value={body}
            disabled={submitting}
            autoFocus
            onChange={
              mode === "note"
                ? hash.onChange
                : (event) => setBody(event.target.value)
            }
            onKeyDown={hash.keyDown}
            onPaste={hash.onPaste}
            onBlur={hash.close}
          />
          {mode === "note" && hash.list}

          {images.length > 0 && (
            <div className="qc-attachments" aria-label="Staged files">
              {images.map((image) => (
                <div key={image.id} className="qc-file-card">
                  <button
                    type="button"
                    className="qc-file-preview-btn"
                    aria-label={`Preview ${image.filename}`}
                    onClick={() => setPreviewImage(image)}
                  >
                    {isVideo(image) ? (
                      <VideoThumbnail src={image.previewUrl} />
                    ) : (
                      <img
                        src={image.previewUrl}
                        alt={image.filename}
                        className="qc-file-preview-img"
                      />
                    )}
                  </button>
                  <div className="qc-file-meta">
                    <span className="qc-file-name">{image.filename}</span>
                    <span className="qc-file-size">
                      {formatByteSize(image.byteSize)}
                    </span>
                  </div>
                  <button
                    type="button"
                    className="qc-file-remove"
                    aria-label={`Remove ${image.filename}`}
                    disabled={submitting}
                    onClick={() =>
                      setImages((prev) =>
                        prev.filter((item) => item.id !== image.id),
                      )
                    }
                  >
                    <DesktopIcon name="X" size={14} />
                  </button>
                </div>
              ))}
              <button
                type="button"
                className="qc-file-add"
                disabled={submitting || capturing}
                onClick={
                  interactiveCapture
                    ? () => void runScreenshot()
                    : handleAttachClick
                }
              >
                <DesktopIcon name="Plus" size={16} />
                <span>Add</span>
              </button>
            </div>
          )}

          {error && (
            <Alert tone="error" size="compact" role="alert">
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}

          {captureNotice === "cancelled" && (
            <Alert size="compact" role="status">
              <AlertDescription>
                Screenshot canceled. Choose Screenshot to try again, or continue
                writing.
              </AlertDescription>
            </Alert>
          )}

          {captureNotice === "nothing-picked" && (
            <Alert size="compact" role="status">
              <AlertDescription>
                No screen or window was chosen. Try again, or continue writing.
              </AlertDescription>
            </Alert>
          )}

          {captureNotice === "recording-limit" && (
            <Alert size="compact" role="status">
              <AlertDescription>
                Recording stopped at the size limit. What was recorded is
                attached.
              </AlertDescription>
            </Alert>
          )}

          <div
            className="qc-properties"
            role="group"
            aria-label="Initial properties"
          >
            {mode === "ticket" && (
              <span className={projectId ? "qc-prop" : "qc-prop qc-prop-empty"}>
                <DraftPropertyPicker
                  label="Project"
                  display={selectedProjectName}
                  icon={<DesktopIcon name="Folder" size={14} />}
                  selected={projectId}
                  disabled={submitting}
                  onSelect={(next) => {
                    setProjectId(next);
                    projectTouchedRef.current = true;
                  }}
                  options={projectOptions}
                />
              </span>
            )}
            {mode !== "note" && (
              <span className={planId ? "qc-prop" : "qc-prop qc-prop-empty"}>
                <DraftPropertyPicker
                  label="Plan"
                  display={selectedPlanName}
                  icon={<DesktopIcon name="Layers" size={14} />}
                  selected={planId}
                  disabled={submitting}
                  onSelect={setPlanId}
                  options={planOptions}
                />
              </span>
            )}
            {chosenTags.map((tag) => (
              <button
                key={tag}
                type="button"
                className="qc-tag-remove"
                aria-label={`Remove tag ${tag}`}
                disabled={submitting}
                onClick={() => toggleTag(tag)}
              >
                <span>{tag}</span>
                <DesktopIcon name="X" size={12} />
              </button>
            ))}
            <span className="qc-prop qc-prop-empty">
              <DraftPropertyPicker
                label="Tags"
                display="Add tag"
                icon={<DesktopIcon name="Tag" size={14} />}
                selected={chosenTags}
                disabled={submitting}
                onSelect={toggleTag}
                onCreate={(created) => {
                  const trimmed = created.trim();
                  if (trimmed) toggleTag(trimmed);
                }}
                options={
                  mode === "note"
                    ? noteTags
                        .filter((choice) => !choice.grouped)
                        .map(({ name }) => ({ value: name, label: name }))
                    : tagOptions
                }
                empty="No tags yet"
              />
            </span>
          </div>
        </div>
      </div>

      <footer className="qc-footer">
        <div className="qc-footer-left">
          {(interactiveCapture || displayCapture) && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={submitting || capturing}
              onClick={() => void runScreenshot()}
            >
              <DesktopIcon name="Crop" size={15} />
              <span>
                {capturing && !displayCapture ? "Capturing…" : "Screenshot"}
              </span>
            </Button>
          )}
          {displayCapture && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={submitting || capturing}
              onClick={() => void runRecording()}
            >
              <DesktopIcon name="Video" size={15} />
              <span>Record</span>
            </Button>
          )}
          <input
            ref={fileInputRef}
            type="file"
            accept={`image/*,.${Object.keys(VIDEO_TYPES).join(",.")}`}
            multiple
            hidden
            aria-label="Attach images or videos"
            onChange={(event) => {
              void client.setBlurGuard(false);
              if (event.currentTarget.files) {
                void stageFiles(event.currentTarget.files);
                event.currentTarget.value = "";
              }
            }}
          />
          {displayCapture ? (
            // Beside Screenshot and Record there is room for the icon alone.
            <IconButton
              type="button"
              label="Attach"
              size="icon-compact"
              disabled={submitting || capturing}
              onClick={handleAttachClick}
            >
              <DesktopIcon name="Paperclip" size={15} />
            </IconButton>
          ) : (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={submitting || capturing}
              onClick={handleAttachClick}
            >
              <DesktopIcon name="Paperclip" size={15} />
              <span>Attach</span>
            </Button>
          )}
        </div>

        <div className="qc-footer-right">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!canSubmit}
            onClick={() => void submit(true)}
          >
            {mode === "note" ? "Save & open" : "Create & open"}
          </Button>
          <Button
            type="button"
            variant="default"
            size="sm"
            busy={submitting}
            disabled={!canSubmit}
            onClick={() => void submit(false)}
          >
            <span>
              {mode === "note"
                ? submitting
                  ? "Saving…"
                  : "Save to Scratchpad"
                : submitting
                  ? "Creating…"
                  : mode === "ticket"
                    ? "Create ticket"
                    : "Create document"}
            </span>
            {!submitting && (
              <span className="ui-kbd-group" aria-hidden="true">
                <Kbd tone="inverted">{macos ? "⌘" : "Ctrl"} ↵</Kbd>
              </span>
            )}
          </Button>
        </div>
      </footer>

      {captureNotice === "permission-denied" && (
        <section
          className="qc-permission"
          role="alert"
          aria-label="Screen recording permission"
        >
          <div className="qc-permission-copy">
            <span className="qc-permission-title">
              <StatusDot tone="blocked" size={8} />
              <span>Screen capture needs permission</span>
            </span>
            <span>
              Allow ticketd in System Settings › Privacy &amp; Security › Screen
              Recording.
            </span>
          </div>
          <div className="qc-permission-actions">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void client.openScreenCaptureSettings()}
            >
              Open System Settings
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                setCaptureNotice(null);
                bodyRef.current?.focus();
              }}
            >
              Not now
            </Button>
          </div>
        </section>
      )}

      <Dialog
        open={previewImage !== null}
        onOpenChange={(open) => {
          if (!open) setPreviewImage(null);
        }}
      >
        {previewImage && (
          <DialogContent
            variant="flush"
            size="sm"
            showCloseButton={false}
            aria-describedby={undefined}
          >
            <div className="qc-lightbox-head">
              <DialogTitle>
                <span className="qc-lightbox-name">
                  {previewImage.filename} ·{" "}
                  {formatByteSize(previewImage.byteSize)}
                </span>
              </DialogTitle>
              <Button
                type="button"
                variant="ghost"
                size="compact"
                onClick={() => setPreviewImage(null)}
              >
                Close
              </Button>
            </div>
            <div className="qc-lightbox-body">
              {isVideo(previewImage) ? (
                <video
                  src={previewImage.previewUrl}
                  aria-label={previewImage.filename}
                  className="qc-lightbox-img"
                  controls
                />
              ) : (
                <img
                  src={previewImage.previewUrl}
                  alt={previewImage.filename}
                  className="qc-lightbox-img"
                />
              )}
            </div>
          </DialogContent>
        )}
      </Dialog>
    </div>
  );
}
