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
import { Crop, Folder, Layers, Paperclip, Plus, Tag, X } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { StatusDot } from "@/components/ui/status-dot";
import { DraftPropertyPicker } from "@/features/tickets/DraftPropertyPicker";
import type { Project } from "@/lib/api/client";
import { failureText } from "@/lib/api/describe-failure";
import type { Plan } from "@/lib/api/plans";
import { loadPreferences } from "@/lib/preferences";
import {
  defaultQuickCaptureClient,
  formatByteSize,
  readFileAsBase64,
  type CaptureKind,
  type QuickCaptureClient,
  type QuickCaptureOpenEvent,
} from "./client";
import "./quick-capture.css";

type StagedImage = {
  id: string;
  filename: string;
  mimeType: string;
  dataBase64: string;
  previewUrl: string;
  byteSize: number;
};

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
  const [mode, setMode] = useState<CaptureKind>("ticket");
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [projectId, setProjectId] = useState<string>("");
  const [projectTouched, setProjectTouched] = useState(false);
  const [planId, setPlanId] = useState<string>("");
  const [tags, setTags] = useState<string[]>([]);
  const [images, setImages] = useState<StagedImage[]>([]);
  const [previewImage, setPreviewImage] = useState<StagedImage | null>(null);
  const [dragOver, setDragOver] = useState(false);

  const [projects, setProjects] = useState<Project[]>([]);
  const [plans, setPlans] = useState<Plan[]>([]);
  const [tagVocabulary, setTagVocabulary] = useState<string[]>([]);
  const [uploadLimit, setUploadLimit] = useState<number>(100 * 1024 * 1024);
  const [interactiveCapture, setInteractiveCapture] = useState(false);
  const [platform, setPlatform] = useState<string>("macos");

  const [permissionNeeded, setPermissionNeeded] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [capturing, setCapturing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestIdRef = useRef<string | null>(null);
  const submitLockRef = useRef(false);

  const rootRef = useRef<HTMLDivElement>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);

  const macos = isMacPlatform(platform);

  const refreshMetadata = useCallback(
    async (overrideActiveProject?: string | null) => {
      const [ctx, nextProjects, nextPlans, nextTags] = await Promise.all([
        client.context().catch(() => null),
        client.projects().catch(() => [] as Project[]),
        client.plans().catch(() => [] as Plan[]),
        client.tags().catch(() => [] as string[]),
      ]);
      setProjects(nextProjects.filter((p) => !p.archived));
      setPlans(nextPlans.filter((p) => !p.archived));
      setTagVocabulary(nextTags);
      if (ctx) {
        setUploadLimit(ctx.uploadLimit);
        setInteractiveCapture(ctx.interactiveCaptureSupported);
        setPlatform(ctx.platform);
      }
      const activeProject =
        overrideActiveProject !== undefined
          ? overrideActiveProject
          : (ctx?.activeProjectId ?? null);
      if (!projectTouched) {
        const valid = nextProjects.find(
          (p) => p.id === activeProject && !p.archived,
        );
        setProjectId(valid ? valid.id : "");
      }
    },
    [client, projectTouched],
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
        setPlatform(ctx.platform);
      }
      if (!projectTouched) {
        const valid = nextProjects.find(
          (p) => p.id === (ctx?.activeProjectId ?? null) && !p.archived,
        );
        setProjectId(valid ? valid.id : "");
      }
    });
    return () => {
      live = false;
    };
  }, [client, projectTouched]);

  // Keep theme in sync when changed in the main window.
  useEffect(() => {
    syncDocumentTheme();
    const onStorage = () => syncDocumentTheme();
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  // Auto-grow body textarea height.
  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(180, Math.max(56, el.scrollHeight))}px`;
  }, [body]);

  // Dynamically resize the frameless native window to fit content cleanly.
  useEffect(() => {
    const node = rootRef.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const report = () => {
      const height = Math.ceil(node.getBoundingClientRect().height);
      if (height > 0) void client.resize(height);
    };
    const observer = new ResizeObserver(report);
    observer.observe(node);
    report();
    return () => observer.disconnect();
  }, [client]);

  const stageFiles = useCallback(
    async (files: Iterable<File>) => {
      const list = Array.from(files).filter(
        (file) =>
          file.type.startsWith("image/") ||
          /\.(png|jpe?g|webp|gif|bmp|avif)$/i.test(file.name),
      );
      if (list.length === 0) return;

      for (const file of list) {
        if (file.size > uploadLimit) {
          setError(
            `${file.name || "Image"} exceeds the ${formatByteSize(uploadLimit)} Workspace upload limit.`,
          );
          return;
        }
      }

      setError(null);
      const additions: StagedImage[] = [];
      for (const file of list) {
        const dataBase64 = await readFileAsBase64(file);
        const mimeType = file.type || "image/png";
        const filename =
          file.name && file.name.trim().length > 0
            ? file.name
            : `pasted-image-${Date.now()}.png`;
        additions.push({
          id: crypto.randomUUID(),
          filename,
          mimeType,
          dataBase64,
          previewUrl: `data:${mimeType};base64,${dataBase64}`,
          byteSize: file.size,
        });
      }
      setImages((prev) => [...prev, ...additions]);
    },
    [uploadLimit],
  );

  const runScreenshot = useCallback(async () => {
    if (capturing || submitting) return;
    setError(null);
    setCapturing(true);
    try {
      const result = await client.captureScreenshot();
      if (result.status === "captured") {
        setPermissionNeeded(false);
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
      } else if (result.status === "permission-denied") {
        setPermissionNeeded(true);
      } else if (result.status === "failed") {
        setError(result.message);
      }
    } catch (reason) {
      setError(failureText(reason, "capture screenshot"));
    } finally {
      setCapturing(false);
      titleRef.current?.focus();
    }
  }, [capturing, client, submitting]);

  // Listen for tray / hotkey open events from Rust backend.
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    let stop: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<QuickCaptureOpenEvent>("ticketd://quick-capture-open", (ev) => {
          if (!active) return;
          syncDocumentTheme();
          if (ev.payload.mode) setMode(ev.payload.mode);
          void refreshMetadata(ev.payload.activeProjectId);
          if (ev.payload.startScreenshot) {
            void runScreenshot();
          } else {
            window.setTimeout(() => titleRef.current?.focus(), 0);
          }
        }),
      )
      .then((unlisten) => {
        if (!active) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, [refreshMetadata, runScreenshot]);

  const isDirty = Boolean(
    title.trim().length > 0 || body.trim().length > 0 || images.length > 0,
  );
  const canSubmit =
    !submitting &&
    !capturing &&
    (mode === "ticket"
      ? title.trim().length > 0
      : title.trim().length > 0 || body.trim().length > 0 || images.length > 0);

  const resetDraft = useCallback(() => {
    setTitle("");
    setBody("");
    setImages([]);
    setTags([]);
    setPlanId("");
    setProjectTouched(false);
    setError(null);
    setPreviewImage(null);
    requestIdRef.current = null;
    titleRef.current?.focus();
  }, []);

  const submit = useCallback(
    async (openAfter: boolean) => {
      if (!canSubmit || submitLockRef.current) return;
      submitLockRef.current = true;
      setSubmitting(true);
      setError(null);
      const requestId = requestIdRef.current ?? crypto.randomUUID();
      requestIdRef.current = requestId;
      try {
        const result = await client.submit({
          kind: mode,
          title: title.trim(),
          body,
          projectId: mode === "ticket" && projectId ? projectId : null,
          planId: planId || null,
          tags,
          images: images.map((img) => ({
            filename: img.filename,
            dataBase64: img.dataBase64,
          })),
          follow: loadPreferences().followCreated,
          openAfter,
          requestId,
        });

        const heading =
          result.kind === "ticket"
            ? `Created ${result.reference ?? "ticket"}`
            : "Created Document";
        const detail =
          result.attachmentCount > 0
            ? result.queuedForDrive
              ? `${result.attachmentCount} image${result.attachmentCount === 1 ? "" : "s"} saved locally and queued for Google Drive.`
              : `${result.attachmentCount} image${result.attachmentCount === 1 ? "" : "s"} attached.`
            : title.trim() || "Saved to your Workspace.";

        if (!openAfter) {
          void client.notifyCreated(heading, detail);
        }

        // Clear in-session draft after confirmed creation.
        setTitle("");
        setBody("");
        setImages([]);
        setTags([]);
        setPlanId("");
        setProjectTouched(false);
        setPreviewImage(null);
        requestIdRef.current = null;
      } catch (reason) {
        setError(failureText(reason, `create ${mode}`));
      } finally {
        setSubmitting(false);
        submitLockRef.current = false;
      }
    },
    [body, canSubmit, client, images, mode, planId, projectId, tags, title],
  );

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      if (previewImage) {
        setPreviewImage(null);
        return;
      }
      void client.hide();
      return;
    }
    const mod = macos ? event.metaKey : event.ctrlKey;
    if (mod && event.key === "1") {
      event.preventDefault();
      setMode("ticket");
      return;
    }
    if (mod && event.key === "2") {
      event.preventDefault();
      setMode("document");
      return;
    }
    if (mod && event.key === "Enter") {
      event.preventDefault();
      void submit(event.shiftKey);
    }
  };

  const handlePaste = (event: ClipboardEvent<HTMLDivElement>) => {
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
        icon: <Folder aria-hidden="true" />,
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
        icon: <Layers aria-hidden="true" />,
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
      onKeyDown={handleKeyDown}
      onPaste={handlePaste}
      onDragOver={(event) => {
        event.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={handleDrop}
    >
      <header className="qc-header" data-tauri-drag-region="">
        <SegmentedControl<CaptureKind>
          aria-label="Capture type"
          value={mode}
          onValueChange={setMode}
          options={[
            { value: "ticket", label: "Ticket" },
            { value: "document", label: "Document" },
          ]}
        />
        <div className="qc-header-right">
          {isDirty && (
            <span className="qc-draft-note">
              Draft kept ·{" "}
              <Button
                type="button"
                variant="link"
                size="inline"
                disabled={submitting}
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
            onClick={() => void client.hide()}
          >
            <X aria-hidden="true" />
          </IconButton>
        </div>
      </header>

      <div className={`qc-content${dragOver ? " qc-drop-active" : ""}`}>
        <input
          ref={titleRef}
          type="text"
          className="qc-title-input"
          aria-label={mode === "ticket" ? "Ticket title" : "Document title"}
          placeholder={mode === "ticket" ? "Ticket title" : "Document title"}
          value={title}
          disabled={submitting}
          autoFocus
          onChange={(event) => setTitle(event.target.value)}
        />

        <textarea
          ref={bodyRef}
          className="qc-body-input"
          aria-label="Notes"
          placeholder="Add Markdown notes or paste a screenshot."
          rows={2}
          value={body}
          disabled={submitting}
          onChange={(event) => setBody(event.target.value)}
        />

        {images.length > 0 && (
          <div className="qc-attachments" aria-label="Staged images">
            {images.map((image) => (
              <div key={image.id} className="qc-file-card">
                <button
                  type="button"
                  className="qc-file-preview-btn"
                  aria-label={`Preview ${image.filename}`}
                  onClick={() => setPreviewImage(image)}
                >
                  <img
                    src={image.previewUrl}
                    alt={image.filename}
                    className="qc-file-preview-img"
                  />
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
                  <X size={12} aria-hidden="true" />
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
              <Plus size={15} aria-hidden="true" />
              <span>Add</span>
            </button>
          </div>
        )}

        {error && (
          <Alert tone="error" size="compact" role="alert">
            <AlertDescription>{error}</AlertDescription>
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
                icon={<Folder aria-hidden="true" />}
                selected={projectId}
                disabled={submitting}
                onSelect={(next) => {
                  setProjectId(next);
                  setProjectTouched(true);
                }}
                options={projectOptions}
              />
            </span>
          )}
          <span className={planId ? "qc-prop" : "qc-prop qc-prop-empty"}>
            <DraftPropertyPicker
              label="Plan"
              display={selectedPlanName}
              icon={<Layers aria-hidden="true" />}
              selected={planId}
              disabled={submitting}
              onSelect={setPlanId}
              options={planOptions}
            />
          </span>
          {tags.map((tag) => (
            <button
              key={tag}
              type="button"
              className="qc-tag-remove"
              aria-label={`Remove tag ${tag}`}
              disabled={submitting}
              onClick={() => toggleTag(tag)}
            >
              <span>{tag}</span>
              <X size={12} aria-hidden="true" />
            </button>
          ))}
          <span className="qc-prop qc-prop-empty">
            <DraftPropertyPicker
              label="Tags"
              display="Add tag"
              icon={<Tag aria-hidden="true" />}
              selected={tags}
              disabled={submitting}
              onSelect={toggleTag}
              onCreate={(created) => {
                const trimmed = created.trim();
                if (trimmed) toggleTag(trimmed);
              }}
              options={tagOptions}
              empty="No tags yet"
            />
          </span>
        </div>
      </div>

      <footer className="qc-footer">
        <div className="qc-footer-left">
          {interactiveCapture && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={submitting || capturing}
              onClick={() => void runScreenshot()}
            >
              <Crop aria-hidden="true" />
              <span>{capturing ? "Capturing…" : "Screenshot"}</span>
            </Button>
          )}
          <input
            ref={fileInputRef}
            type="file"
            accept="image/*"
            multiple
            hidden
            aria-label="Attach images"
            onChange={(event) => {
              void client.setBlurGuard(false);
              if (event.currentTarget.files) {
                void stageFiles(event.currentTarget.files);
                event.currentTarget.value = "";
              }
            }}
          />
          <Button
            type="button"
            variant="ghost"
            size="compact"
            disabled={submitting || capturing}
            onClick={handleAttachClick}
          >
            <Paperclip aria-hidden="true" />
            <span>Attach</span>
          </Button>
        </div>

        <div className="qc-footer-right">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!canSubmit}
            onClick={() => void submit(true)}
          >
            Create &amp; open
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
              {submitting
                ? "Creating…"
                : mode === "ticket"
                  ? "Create ticket"
                  : "Create document"}
            </span>
            {!submitting && (
              <span className="ui-kbd-group" aria-hidden="true">
                <Kbd tone="inverted">{macos ? "⌘" : "Ctrl"}</Kbd>
                <Kbd tone="inverted">↵</Kbd>
              </span>
            )}
          </Button>
        </div>
      </footer>

      {permissionNeeded && (
        <section
          className="qc-permission"
          aria-label="Screen recording permission"
        >
          <div className="qc-permission-copy">
            <span className="qc-permission-title">
              <StatusDot tone="blocked" />
              <span>Screen capture needs permission</span>
            </span>
            <span className="qc-permission-desc">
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
              onClick={() => setPermissionNeeded(false)}
            >
              Not now
            </Button>
          </div>
        </section>
      )}

      {previewImage && (
        <div
          className="qc-lightbox-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={`Preview ${previewImage.filename}`}
          onClick={(event) => {
            if (event.target === event.currentTarget) setPreviewImage(null);
          }}
        >
          <div className="qc-lightbox-card">
            <div className="qc-lightbox-head">
              <span className="qc-lightbox-name">
                {previewImage.filename} ·{" "}
                {formatByteSize(previewImage.byteSize)}
              </span>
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
              <img
                src={previewImage.previewUrl}
                alt={previewImage.filename}
                className="qc-lightbox-img"
              />
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
