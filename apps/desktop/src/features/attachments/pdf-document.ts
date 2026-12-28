import type { PDFPageProxy, PDFWorker } from "pdfjs-dist";
import type { PdfText } from "./pdf-excerpt";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";

/** A page's size in CSS pixels at 100%. */
export type PdfPageSize = { width: number; height: number };

export type PdfRender = { done: Promise<void>; cancel: () => void };

/**
 * A parsed PDF with page sizes for the full viewer. This is
 * the only file that imports the library, and it loads lazily, so the app opens
 * without it and tests replace this module whole.
 */
export interface PdfDocument {
  readonly pages: readonly PdfPageSize[];
  /** Paints one page into `canvas`, whose pixel size becomes `scale` times its 100% size. */
  render(index: number, canvas: HTMLCanvasElement, scale: number): PdfRender;
  /** The page's words and where they sit, for the context kept with a region. */
  text(index: number): Promise<PdfText[]>;
  destroy(): void;
}

/** The file could not be opened as a PDF: damaged, protected or not a PDF at all. */
export class PdfUnreadable extends Error {
  constructor(options?: { cause: unknown }) {
    super("This PDF could not be rendered.", options);
    this.name = "PdfUnreadable";
  }
}

const SIZE_BATCH = 64;

/** Started once a PDF has opened, so the next one doesn't wait for its worker to start. */
let readyWorker: PDFWorker | null = null;

/**
 * Opens a PDF from its bytes. Nothing leaves this computer and nothing runs from
 * the file: the worker is bundled with the app (same origin, no CDN), scripting
 * and XFA forms are off, fonts are drawn as glyph shapes rather than loaded as
 * font files, and WASM image decoders and external resource files are not
 * fetched (the app's CSP allows no network, not even to itself).
 */
async function startPdf(bytes: Uint8Array, signal?: AbortSignal) {
  const pdfjs = await import("pdfjs-dist/legacy/build/pdf.mjs");
  signal?.throwIfAborted();
  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
  const verbosity = pdfjs.VerbosityLevel.ERRORS;
  // Each PDF has a worker of its own, so closing one stops all it was doing.
  const worker = readyWorker ?? new pdfjs.PDFWorker({ verbosity });
  readyWorker = null;
  const task = pdfjs.getDocument({
    data: bytes,
    worker,
    disableFontFace: true,
    useSystemFonts: true,
    useWasm: false,
    useWorkerFetch: false,
    enableXfa: false,
    disableAutoFetch: true,
    disableStream: true,
    verbosity,
  });
  const prepareNext = () => {
    readyWorker ??= new pdfjs.PDFWorker({ verbosity });
  };
  task.promise.then(prepareNext, prepareNext);
  const destroy = () => {
    void task
      .destroy()
      .catch(() => {})
      .finally(() => worker.destroy());
  };
  return { pdfjs, task, destroy };
}

function paintPage(
  page: PDFPageProxy,
  canvas: HTMLCanvasElement,
  scale: number,
) {
  const viewport = page.getViewport({ scale });
  canvas.width = Math.max(1, Math.floor(viewport.width));
  canvas.height = Math.max(1, Math.floor(viewport.height));
  return page.render({ canvas, viewport });
}

/** Render the first page within the card dimensions and return the total page count. */
export async function renderPdfFirstPage(
  bytes: Uint8Array,
  canvas: HTMLCanvasElement,
  maxWidth: number,
  maxHeight: number,
  signal?: AbortSignal,
): Promise<number> {
  const { task, destroy } = await startPdf(bytes, signal);
  let running: ReturnType<typeof paintPage> | undefined;
  let abort: (() => void) | undefined;
  const cancelled = new Promise<never>((_, reject) => {
    abort = () => {
      reject(signal?.reason);
      running?.cancel();
    };
    signal?.addEventListener("abort", abort, { once: true });
  });

  async function draw() {
    const document = await task.promise;
    signal?.throwIfAborted();
    const page = await document.getPage(1);
    try {
      signal?.throwIfAborted();
      const { width, height } = page.getViewport({ scale: 1 });
      const scale = Math.min(maxWidth / width, maxHeight / height);
      running = paintPage(page, canvas, scale);
      await running.promise;
      return document.numPages;
    } finally {
      page.cleanup();
    }
  }

  try {
    signal?.throwIfAborted();
    // A worker destroyed during parsing may never answer its pending request.
    // Settle the thumbnail independently so it releases its scheduling slot.
    return await Promise.race([draw(), cancelled]);
  } finally {
    if (abort) signal?.removeEventListener("abort", abort);
    destroy();
  }
}

export async function openPdf(bytes: Uint8Array): Promise<PdfDocument> {
  const { pdfjs, task, destroy } = await startPdf(bytes);
  try {
    const document = await task.promise;
    const sizes: PdfPageSize[] = [];
    for (let first = 1; first <= document.numPages; first += SIZE_BATCH) {
      const batch = await Promise.all(
        Array.from(
          { length: Math.min(SIZE_BATCH, document.numPages - first + 1) },
          async (_, offset) => {
            const page = await document.getPage(first + offset);
            const { width, height } = page.getViewport({ scale: 1 });
            page.cleanup();
            return { width, height };
          },
        ),
      );
      sizes.push(...batch);
    }
    if (sizes.length === 0) throw new Error("The PDF has no pages.");
    return {
      pages: sizes,
      render(index, canvas, scale) {
        let cancelled = false;
        let running: ReturnType<typeof paintPage> | null = null;
        const done = (async () => {
          const page = await document.getPage(index + 1);
          if (cancelled) return;
          running = paintPage(page, canvas, scale);
          try {
            await running.promise;
          } catch (reason) {
            if (!(reason instanceof pdfjs.RenderingCancelledException))
              throw reason;
          } finally {
            page.cleanup();
          }
        })();
        return {
          done,
          cancel() {
            cancelled = true;
            running?.cancel();
          },
        };
      },
      async text(index) {
        const page = await document.getPage(index + 1);
        try {
          const viewport = page.getViewport({ scale: 1 });
          const { items } = await page.getTextContent();
          return items.flatMap((item) => {
            if (!("str" in item) || !item.str.trim()) return [];
            const [, , , , x, y] = item.transform as number[];
            const [, baseline] = viewport.convertToViewportPoint(x!, y!);
            const part = (value: number) =>
              Math.round((value / viewport.height) * 10_000);
            return [
              {
                text: item.str,
                top: part(baseline! - item.height),
                bottom: part(baseline!),
              },
            ];
          });
        } finally {
          page.cleanup();
        }
      },
      destroy,
    };
  } catch (reason) {
    destroy();
    throw new PdfUnreadable({ cause: reason });
  }
}
