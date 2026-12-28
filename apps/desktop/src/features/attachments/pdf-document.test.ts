import { beforeEach, expect, test, vi } from "vitest";
import { openPdf } from "./pdf-document";

const pdfjs = vi.hoisted(() => ({
  started: [] as { destroy: ReturnType<typeof vi.fn> }[],
  used: [] as unknown[],
}));

vi.mock("pdfjs-dist/legacy/build/pdf.worker.min.mjs?url", () => ({
  default: "pdf.worker.mjs",
}));
vi.mock("pdfjs-dist/legacy/build/pdf.mjs", () => ({
  GlobalWorkerOptions: {},
  VerbosityLevel: { ERRORS: 0 },
  PDFWorker: class {
    destroy = vi.fn();
    constructor() {
      pdfjs.started.push(this);
    }
  },
  getDocument: ({ data, worker }: { data: Uint8Array; worker: unknown }) => {
    pdfjs.used.push(worker);
    const page = {
      getViewport: () => ({ width: 612, height: 792 }),
      cleanup() {},
    };
    return {
      promise: data.length
        ? Promise.resolve({ numPages: 1, getPage: async () => page })
        : Promise.reject(new Error("Invalid PDF")),
      destroy: async () => {},
    };
  },
}));

beforeEach(() => {
  pdfjs.used.length = 0;
});

const bytes = new Uint8Array([1]);

test("a PDF takes the worker started ahead, and closing it ends only its own", async () => {
  const first = await openPdf(bytes);
  const second = await openPdf(bytes);
  const [own, ready, next] = pdfjs.started;
  expect(pdfjs.used).toEqual([own, ready]);
  first.destroy();
  await vi.waitFor(() => expect(own!.destroy).toHaveBeenCalledOnce());
  expect(ready!.destroy).not.toHaveBeenCalled();
  second.destroy();
  await vi.waitFor(() => expect(ready!.destroy).toHaveBeenCalledOnce());
  expect(next!.destroy).not.toHaveBeenCalled();
});

test("a damaged PDF ends its worker and leaves one ready", async () => {
  await expect(openPdf(new Uint8Array())).rejects.toThrow(
    "This PDF could not be rendered.",
  );
  const [damaged] = pdfjs.used as typeof pdfjs.started;
  await vi.waitFor(() => expect(damaged!.destroy).toHaveBeenCalledOnce());
  const ready = pdfjs.started.at(-1);
  expect(ready).not.toBe(damaged);
  await openPdf(bytes);
  expect(pdfjs.used[1]).toBe(ready);
});
