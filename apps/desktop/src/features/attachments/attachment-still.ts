import { use, useEffect, useState } from "react";
import {
  StorageChecks,
  THUMBNAIL_AWAY,
  THUMBNAIL_HERE,
  type ThumbnailAvailability,
} from "@/features/sync-review/availability";
import { useVisible } from "@/lib/workspace-reads";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { prepareReport } from "./html-report";
import { fileType, purged } from "./file-words";
import { renderPdfFirstPage } from "./pdf-document";
import { cardWorkspace, readCardPreview } from "./card-preview";
import { useNearViewport } from "./use-near-viewport";

export { StorageChecks, THUMBNAIL_AWAY, THUMBNAIL_HERE };

/** A picture's still is the picture itself, up to the inline limit. */
const IMAGE_LIMIT = 5 * 1024 * 1024;
/** A report is read whole for its still, so the larger ones keep their tile. */
const HTML_LIMIT = 2 * 1024 * 1024;
/** A PDF is read whole for its first page, so only the smaller ones get a still. */
const PDF_LIMIT = 8 * 1024 * 1024;
/** An SVG is read whole into its still's address, so only the small ones get one. */
const SVG_STILL_LIMIT = 512 * 1024;
/** The first page is drawn this wide: the paper in a card is 109px, at 2x with room. */
const PAPER_WIDTH = 240;
const PAPER_MAX_HEIGHT = 480;
const IMAGE = /\.(png|jpe?g|gif|webp|bmp)$/i;
const HTML = /\.html?$/i;
const PDF = /\.pdf$/i;
const SVG = /\.svg$/i;
const VIDEO = /\.(mp4|m4v|mov|webm)$/i;

/** What a card could show in place of its tile, from the file alone. */
export function stillKind(
  file: Attachment,
): "image" | "svg" | "html" | "pdf" | null {
  if (
    file.kind !== "local_snapshot" ||
    file.quarantined ||
    purged(file) ||
    file.size_bytes === null
  )
    return null;
  if (IMAGE.test(file.original_filename) && file.size_bytes <= IMAGE_LIMIT)
    return "image";
  if (HTML.test(file.original_filename) && file.size_bytes <= HTML_LIMIT)
    return "html";
  if (PDF.test(file.original_filename) && file.size_bytes <= PDF_LIMIT)
    return "pdf";
  if (SVG.test(file.original_filename) && file.size_bytes <= SVG_STILL_LIMIT)
    return "svg";
  return null;
}

type PictureStill = {
  kind: "image";
  url: string;
  loaded: boolean;
  onLoad: () => void;
  onError: () => void;
};

/** The film itself, stopped at its first picture. */
type VideoStill = Omit<PictureStill, "kind"> & { kind: "video" };

export type Still =
  | PictureStill
  | VideoStill
  | { kind: "html"; srcdoc: string }
  | { kind: "pdf"; url: string; pages: number }
  | { kind: "text"; text: string };

// The app reads four files at once (`READS` in attachment_media.rs), and an opened file
// waits behind the stills already asked for. Keep the slot until the passive image
// answers, including when the image is outside browser lazy-loading range.
const CONCURRENT = 4;
const IMAGE_ANSWER_MS = 10_000;
const RETRY_MS = [50, 150, 400, 1000];
let retryNumber = 0;

// Keep a few report and PDF stills so folding a list or revisiting a ticket
// doesn't read them again. A replacement has its own payload locator.
const KEPT = 8;
const kept = new Map<string, string | null>();
const keptPages = new Map<string, { url: string; pages: number }>();
const keptSvgs = new Map<string, string>();
const waiting: Array<() => void> = [];
let running = 0;

/** Starts waiting reads while there is room. A read whose card has left is dropped
 *  without taking a turn, so it can never hold up the ones behind it. */
function pump() {
  while (running < CONCURRENT) {
    const next = waiting.shift();
    if (!next) return;
    next();
  }
}

export function scheduleStillRead<T>(
  task: () => Promise<T>,
  cancelled: () => boolean,
) {
  return new Promise<T | undefined>((resolve, reject) => {
    waiting.push(() => {
      if (cancelled()) {
        resolve(undefined);
        return;
      }
      running += 1;
      task()
        .then(resolve, reject)
        .finally(() => {
          running -= 1;
          pump();
        });
    });
    pump();
  });
}

async function reportStill(
  workspace: string,
  id: string,
  locator: string,
  cancelled: () => boolean,
) {
  const key = `${workspace}/${id}/${locator}`;
  if (kept.has(key)) return kept.get(key) ?? null;
  const source = await scheduleStillRead(
    () => attachments.html(workspace, id),
    cancelled,
  );
  if (source === undefined) return null;
  const report = prepareReport(source);
  const srcdoc = report.unusable ? null : report.srcdoc;
  kept.set(key, srcdoc);
  if (kept.size > KEPT) kept.delete(kept.keys().next().value!);
  return srcdoc;
}

export async function drawPdfStill(bytes: Uint8Array, signal?: AbortSignal) {
  const canvas = window.document.createElement("canvas");
  const pages = await renderPdfFirstPage(
    bytes,
    canvas,
    PAPER_WIDTH,
    PAPER_MAX_HEIGHT,
    signal,
  );
  signal?.throwIfAborted();
  return { url: canvas.toDataURL("image/png"), pages };
}

/** The first page of a stored PDF, drawn once as a small image. */
async function pdfStill(
  workspace: string,
  id: string,
  locator: string,
  signal: AbortSignal,
) {
  const key = `${workspace}/${id}/${locator}`;
  const had = keptPages.get(key);
  if (had) return had;
  const still = await scheduleStillRead(
    async () => {
      const bytes = await attachments.pdf(workspace, id);
      signal.throwIfAborted();
      return drawPdfStill(bytes, signal);
    },
    () => signal.aborted,
  );
  // A failure is not kept: it may be only that the file was not here yet, and the
  // card asks again when it is. (`useStill` leaves the tile on a failure.)
  if (signal.aborted || still === undefined) return null;
  void attachments.recordPdfPages(workspace, id, still.pages).catch(() => {});
  keptPages.set(key, still);
  if (keptPages.size > KEPT) keptPages.delete(keptPages.keys().next().value!);
  return still;
}

/**
 * A stored SVG as a picture, on the same terms as the viewer (`SvgStage`): read
 * as text and drawn by an `<img>` from a data address, so no script runs and
 * nothing loads. It is never put in the page as markup.
 */
async function svgStill(
  workspace: string,
  id: string,
  locator: string,
  cancelled: () => boolean,
) {
  const key = `${workspace}/${id}/${locator}`;
  const had = keptSvgs.get(key);
  if (had) return had;
  const source = await scheduleStillRead(
    () => attachments.text(workspace, id),
    cancelled,
  );
  if (source === undefined) return null;
  const url = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(source)}`;
  keptSvgs.set(key, url);
  if (keptSvgs.size > KEPT) keptSvgs.delete(keptSvgs.keys().next().value!);
  return url;
}

function loadPicture(
  kind: "image" | "video",
  id: string,
  locator: string,
  show: (still: PictureStill | VideoStill | null) => void,
) {
  let active = true;
  let approvedUrl: string | undefined;
  let cancelImage: (() => void) | undefined;
  let retryTimer: number | undefined;
  let attempt = 0;

  async function run() {
    const loaded = await scheduleStillRead(
      async () => {
        if (!approvedUrl) {
          const workspace = await cardWorkspace();
          if (!active) return;
          const info = await readCardPreview(workspace, id, locator);
          if (
            info.attachment.locator !== locator ||
            info.status !== "available" ||
            !info.media_type?.startsWith(`${kind}/`)
          )
            return;
          approvedUrl = attachments.mediaUrl(
            workspace,
            id,
            info.attachment.locator,
          );
        }
        if (!active) return;

        const separator = approvedUrl.includes("?") ? "&" : "?";
        const url =
          attempt === 0
            ? approvedUrl
            : `${approvedUrl}${separator}thumbnail_retry=${++retryNumber}`;
        return new Promise<boolean>((resolve) => {
          let finished = false;
          const finish = (ok: boolean) => {
            if (finished) return;
            finished = true;
            cancelImage = undefined;
            window.clearTimeout(timer);
            if (active) show(ok ? { ...picture, loaded: true } : null);
            resolve(ok);
          };
          const timer = window.setTimeout(() => finish(false), IMAGE_ANSWER_MS);
          cancelImage = () => finish(false);
          const picture: PictureStill | VideoStill = {
            kind,
            // Asking for a moment makes the web view paint it without playing.
            url: kind === "video" ? `${url}#t=0.1` : url,
            loaded: false,
            onLoad: () => finish(true),
            onError: () => finish(false),
          };
          show(picture);
        });
      },
      () => !active,
    );
    if (!active || loaded !== false) return;

    // A passive <img> can't tell a workspace that is briefly closed from a decode
    // error. Retry a bounded number of times, releasing the slot during each backoff.
    const delay = RETRY_MS[attempt++];
    if (delay !== undefined) retryTimer = window.setTimeout(start, delay);
  }

  function start() {
    void run().catch(() => {});
  }

  start();
  return () => {
    // While still active, so the unanswered image goes: it may have loaded already and
    // would not say so to the next try.
    cancelImage?.();
    active = false;
    window.clearTimeout(retryTimer);
  };
}

const isDrawn = (still: Still | null) =>
  still?.kind === "image" || still?.kind === "video"
    ? still.loaded
    : still !== null;

/** `cover` stands for an Artifact: a picture, a first page or a film's first picture. */
type StillFormats =
  "all" | "all-with-text" | "picture" | "picture-or-pdf" | "cover";

/** What a file's still is made from where these formats are shown, if it has one. */
function stillSource(file: Attachment | undefined, formats: StillFormats) {
  const candidate = file ? stillKind(file) : null;
  const canReadExcerpt =
    formats === "all-with-text" &&
    file &&
    file.kind === "local_snapshot" &&
    !file.quarantined &&
    !purged(file) &&
    !HTML.test(file.original_filename) &&
    !PDF.test(file.original_filename) &&
    !SVG.test(file.original_filename) &&
    ["text", "code", "table", "file"].includes(
      fileType(file.original_filename).family,
    );
  return (
    (candidate === "image" ||
    candidate === "svg" ||
    formats === "all" ||
    formats === "all-with-text" ||
    (candidate === "pdf" &&
      (formats === "picture-or-pdf" || formats === "cover"))
      ? candidate
      : null) ??
    (formats === "cover" && file && VIDEO.test(file.original_filename)
      ? "video"
      : canReadExcerpt
        ? "text"
        : null)
  );
}

/**
 * The still for a card or thumbnail, asked for only when it is near the
 * viewport and the file is here. During a storage recheck, retain the existing
 * still and wait for confirmation before asking for bytes again.
 */
export function useStill(
  file: Attachment | undefined,
  wanted: boolean,
  formats: StillFormats = "all",
  confirmed = true,
): Still | null {
  const kind = stillSource(file, formats);
  const id = wanted && kind ? file?.id : null;
  const locator = file?.locator ?? "";
  const scope = useWorkspaceScope();
  const [still, setStill] = useState<Still | null>(null);
  const [request, setRequest] = useState({ scope, id, kind, locator });
  if (
    request.scope !== scope ||
    request.id !== id ||
    request.kind !== kind ||
    request.locator !== locator
  ) {
    setRequest({ scope, id, kind, locator });
    setStill(null);
  }
  const painted = isDrawn(still);
  // Asked only while it waits: a still on screen is not drawn again for a check.
  const checking = id && kind && !painted ? use(StorageChecks).has(id) : false;
  const current = confirmed && !checking;
  const visible = useVisible();
  useEffect(() => {
    if (!visible || !current || !id || !kind || painted) return;
    if (kind === "image" || kind === "video")
      return loadPicture(kind, id, locator, setStill);

    const controller = new AbortController();
    const { signal } = controller;
    void (async () => {
      const workspace = await cardWorkspace();
      if (kind === "svg") {
        const url = await svgStill(
          workspace,
          id,
          locator,
          () => signal.aborted,
        );
        if (signal.aborted || !url) return;
        const picture: PictureStill = {
          kind: "image",
          url,
          loaded: false,
          onLoad: () => setStill({ ...picture, loaded: true }),
          onError: () => setStill(null),
        };
        setStill(picture);
        return;
      }
      if (kind === "pdf") {
        const page = await pdfStill(workspace, id, locator, signal);
        if (!signal.aborted && page) setStill({ kind, ...page });
        return;
      }
      if (kind === "text") {
        if (signal.aborted) return;
        const info = await readCardPreview(workspace, id, locator);
        if (
          !signal.aborted &&
          info.status === "unsupported" &&
          info.text_excerpt
        )
          setStill({ kind, text: info.text_excerpt.text });
        return;
      }
      const srcdoc = await reportStill(
        workspace,
        id,
        locator,
        () => signal.aborted,
      );
      if (!signal.aborted && srcdoc) setStill({ kind, srcdoc });
    })().catch(() => {});
    return () => {
      controller.abort();
    };
  }, [scope, id, kind, locator, visible, current, painted]);
  return still;
}

/**
 * Share the thumbnail's viewport gate with consumers of its still metadata. A row that
 * leaves the view before its still is drawn stops waiting for it, so after a quick scroll
 * the rows in view do not wait behind every row passed.
 */
export function useNearStill(
  file: Attachment | undefined,
  formats: "picture" | "picture-or-pdf" | "cover",
  { available, current }: ThumbnailAvailability = {
    available: true,
    current: true,
  },
) {
  const [drawn, setDrawn] = useState(false);
  const waits = available && !drawn && stillSource(file, formats) !== null;
  const [ref, near] = useNearViewport<HTMLSpanElement>(waits && "pane");
  const still = useStill(file, near && available, formats, current);
  if (drawn !== isDrawn(still)) setDrawn(!drawn);
  return { ref, near, still };
}
