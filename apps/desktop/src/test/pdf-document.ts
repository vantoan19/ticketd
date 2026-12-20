import { vi } from "vitest";

export function pdfDocument(
  getDocument: ReturnType<typeof vi.fn>,
  pages: number,
  pending?: Promise<void>,
) {
  const cancel = vi.fn();
  const draw = vi.fn(() => ({ promise: pending ?? Promise.resolve(), cancel }));
  const viewport = vi.fn(({ scale }: { scale: number }) => ({
    width: 612 * scale,
    height: 792 * scale,
  }));
  const getPage = vi.fn().mockResolvedValue({
    getViewport: viewport,
    cleanup: vi.fn(),
    render: draw,
  });
  const destroy = vi.fn().mockResolvedValue(undefined);
  getDocument.mockReturnValue({
    promise: Promise.resolve({ numPages: pages, getPage }),
    destroy,
  });
  return { getPage, viewport, draw, destroy, cancel };
}
