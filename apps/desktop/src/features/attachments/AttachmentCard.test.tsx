// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { pdfDocument } from "@/test/pdf-document";
import { AttachmentCard } from "./AttachmentCard";
import { fitName } from "./file-name";
import { deferred } from "@/lib/workspace-reads/test-support";
import { Visibility } from "@/lib/workspace-reads";
import type { Attachment } from "@/lib/api/attachments";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {},
  convertFileSrc: (value: string) =>
    `http://attachment-media.localhost/${value}`,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
const { getDocument } = vi.hoisted(() => ({ getDocument: vi.fn() }));
vi.mock("pdfjs-dist/legacy/build/pdf.mjs", () => ({
  GlobalWorkerOptions: {},
  VerbosityLevel: { ERRORS: 0 },
  PDFWorker: class {
    destroy() {}
  },
  getDocument,
}));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

function stored(id: string, name: string, size = 4096): Attachment {
  return {
    id,
    display_name: name,
    original_filename: name,
    size_bytes: size,
    kind: "local_snapshot",
    locator: `${id}/bytes/${name}`,
  };
}
function info(file: Attachment, media_type: string | null = "image/png") {
  return {
    attachment: file,
    status: "available",
    media_type,
    message: null,
    can_open: true,
    usage: { total: 0, legacy_drafts_pending: false, entries: [] },
  };
}

/**
 * An IntersectionObserver the test drives: `arrive()` brings every card near,
 * `arrive(false)` takes it away, and `arrive(false, 0)` hides the page it is on.
 * `margins` are the ones asked for, from the window and from what scrolls.
 */
function viewport({ scrollMargin = true } = {}) {
  const callbacks: Array<(entries: IntersectionObserverEntry[]) => void> = [];
  const margins: object[] = [];
  class Observer {
    constructor(
      callback: (entries: IntersectionObserverEntry[]) => void,
      asked: object,
    ) {
      callbacks.push(callback);
      margins.push(asked);
    }
    observe() {}
    disconnect() {}
  }
  if (scrollMargin)
    Object.defineProperty(Observer.prototype, "scrollMargin", { value: "" });
  vi.stubGlobal("IntersectionObserver", Observer);
  const arrive = (isIntersecting = true, width = 240) =>
    act(() => {
      for (const callback of callbacks)
        callback([
          {
            isIntersecting,
            boundingClientRect: new DOMRect(0, 0, width, width),
          } as unknown as IntersectionObserverEntry,
        ]);
    });
  return Object.assign(arrive, { margins });
}

test("a card is a labeled tile with the app's type word and size, and one action", () => {
  const onOpen = vi.fn();
  render(
    <AttachmentCard
      file={stored("l", "e2e-run.log", 2.4 * 1048576)}
      onOpen={onOpen}
    />,
  );
  const card = screen.getByRole("button", { name: "e2e-run.log" });
  expect(card.textContent).toContain("LOG");
  expect(card.textContent).toContain("Log · 2.4 MB");
  // The storage is not mentioned when the file is simply here.
  expect(card.textContent).not.toContain("On this computer");
  fireEvent.click(card);
  expect(onOpen).toHaveBeenCalledTimes(1);
});

test("storage replaces the type word only when the file isn't simply here", () => {
  const html = stored("h", "load-test.html", 3.4 * 1048576);
  const view = render(
    <AttachmentCard
      file={html}
      storage={{ id: "h", state: "not_downloaded", progress: null }}
      onOpen={() => {}}
    />,
  );
  expect(screen.getByText("Not downloaded · 3.4 MB")).toBeTruthy();
  view.rerender(
    <AttachmentCard file={{ ...html, quarantined: true }} onOpen={() => {}} />,
  );
  expect(screen.getByText("Quarantined · 3.4 MB")).toBeTruthy();
  view.rerender(
    <AttachmentCard
      file={{ ...html, kind: "external_reference", uploaded_copy: false }}
      onOpen={() => {}}
    />,
  );
  // Without Drive's details the card says only where the file is.
  expect(screen.getByText("Google Drive")).toBeTruthy();
  expect(screen.getByRole("button").textContent).toContain("HTML ↗");
});

test("an authored label names the card and the file name moves to the tooltip", () => {
  render(
    <AttachmentCard
      file={stored("l", "e2e-run.log")}
      label="Run log"
      onOpen={() => {}}
    />,
  );
  expect(screen.getByRole("button", { name: "Run log" })).toBeTruthy();
});

test("a kept version names its file format beside the text excerpt", async () => {
  const arrive = viewport();
  const file = stored("kept-log", "build.log");
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : {
          ...info(file, null),
          status: "unsupported",
          text_excerpt: { text: "Checks passed", truncated: false },
        },
  );
  render(
    <AttachmentCard
      file={file}
      label="Build results"
      keptVersionLabel="Version 2"
      showTextExcerpt
      onOpen={() => {}}
    />,
  );
  arrive();
  await screen.findByText("Checks passed");
  expect(
    screen.getByRole("button", { name: "Build results" }).textContent,
  ).toContain("Version 2 · Log · 4 KB");
});

test("a long name gives way in the middle and keeps its end", () => {
  expect(fitName("refund.png")).toEqual({ text: "refund.png", cut: false });
  const long = "PSP Refunds API v3 — partial captures (signed) 2026-11-25.pdf";
  const { text, cut } = fitName(long);
  expect(cut).toBe(true);
  expect(text.endsWith(long.slice(-14))).toBe(true);
  expect(text).toContain("…" + long.slice(-14));
  expect(text.length).toBeLessThan(long.length);
});

test("a still is asked for only once the card is near the viewport", async () => {
  const arrive = viewport();
  const file = stored("img", "board.png");
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id" ? "workspace" : info(file),
  );
  render(<AttachmentCard file={file} onOpen={() => {}} />);
  expect(invoke).not.toHaveBeenCalled();
  arrive();
  const picture = await screen.findByRole("presentation", { hidden: true });
  expect(picture.getAttribute("src")).toContain("/img");
  // A picture that fails to decode keeps the tile, silently.
  fireEvent.error(picture);
  expect(screen.queryByRole("presentation", { hidden: true })).toBeNull();
  expect(screen.getByRole("button").textContent).toContain("PNG");
});

/** A report's card brought near, with its frame drawn. */
async function reportCard(id: string, arrive: () => void) {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_html") return "<h1>Refunds</h1>";
    return null;
  });
  const { container } = render(
    <AttachmentCard file={stored(id, "report.html", 2048)} onOpen={() => {}} />,
  );
  arrive();
  await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
  return container;
}

test("an HTML report's still is the sanitised report in a sandboxed frame, read only when near", async () => {
  const arrive = viewport();
  const file = stored("report", "report.html", 2048);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_html")
      return '<h1 onclick="steal()">Refunds</h1><script>alert(1)</script><a href="https://x.test">go</a>';
    return null;
  });
  const { container } = render(
    <AttachmentCard file={file} onOpen={() => {}} />,
  );
  expect(invoke).not.toHaveBeenCalledWith("attachment_html", expect.anything());
  arrive();
  await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
  const frame = container.querySelector("iframe")!;
  // No scripts, forms, popups or the app's origin: an empty sandbox.
  expect(frame.getAttribute("sandbox")).toBe("");
  expect(frame.getAttribute("aria-hidden")).toBe("true");
  const doc = frame.getAttribute("srcdoc") ?? "";
  expect(doc).toContain("Content-Security-Policy");
  expect(doc).toContain("Refunds");
  expect(doc).not.toContain("<script");
  expect(doc).not.toContain("onclick");
  expect(doc).not.toContain("https://x.test");
  expect(invoke).toHaveBeenCalledWith("attachment_preview", {
    workspace: "workspace",
    id: file.id,
    staticOnly: true,
  });
  expect(invoke).not.toHaveBeenCalledWith(
    "open_html_preview",
    expect.anything(),
  );
});

test("a report's frame goes once its card is far away, and returns with it", async () => {
  const arrive = viewport();
  const container = await reportCard("far-report", arrive);
  // Far away is more than a screen from the window, and from its pane's edge.
  expect(arrive.margins).toContainEqual({
    rootMargin: "100% 0px",
    scrollMargin: "100% 0px",
  });
  arrive(false);
  expect(container.querySelector("iframe")).toBeNull();
  arrive();
  await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
});

test("a report's frame stays on a zero-width layout tick while visible", async () => {
  const arrive = viewport();
  const container = await reportCard("hidden-report", arrive);
  const frame = container.querySelector("iframe");
  arrive(false, 0);
  expect(container.querySelector("iframe")).toBe(frame);
});

test("leaving a ticket with 27 HTML reports drops every report iframe and scrolling drops far ones", async () => {
  const observers = new Map<
    Element,
    (entries: IntersectionObserverEntry[]) => void
  >();
  class PerElementObserver {
    private callback: (entries: IntersectionObserverEntry[]) => void;
    private observed = new Set<Element>();
    constructor(callback: (entries: IntersectionObserverEntry[]) => void) {
      this.callback = callback;
    }
    observe(element: Element) {
      this.observed.add(element);
      observers.set(element, this.callback);
    }
    disconnect() {
      for (const element of this.observed) observers.delete(element);
      this.observed.clear();
    }
  }
  Object.defineProperty(PerElementObserver.prototype, "scrollMargin", {
    value: "",
  });
  vi.stubGlobal("IntersectionObserver", PerElementObserver);

  let htmlReads = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_html") {
      htmlReads += 1;
      return "<h1>Report</h1>";
    }
    return null;
  });

  const reports = Array.from({ length: 27 }, (_, index) =>
    stored(`report-27-${index}`, `report-${index}.html`, 2048),
  );
  const view = (hidden: boolean) => (
    <Visibility hidden={hidden}>
      <div>
        {reports.map((file) => (
          <AttachmentCard key={file.id} file={file} onOpen={() => {}} />
        ))}
      </div>
    </Visibility>
  );
  const { container, rerender } = render(view(false));
  const cards = [...container.querySelectorAll(".file-card")];
  expect(cards).toHaveLength(27);

  const setNear = (indexes: number[], isIntersecting: boolean) =>
    act(() => {
      for (const index of indexes) {
        const element = cards[index]!;
        observers.get(element)?.([
          {
            target: element,
            isIntersecting,
            boundingClientRect: new DOMRect(0, 0, 240, 150),
          } as unknown as IntersectionObserverEntry,
        ]);
      }
    });

  // Bring the first 6 cards into view.
  setNear([0, 1, 2, 3, 4, 5], true);
  await waitFor(() =>
    expect(container.querySelectorAll("iframe")).toHaveLength(6),
  );
  const readsBeforeScroll = htmlReads;

  // Scroll down: first 6 leave the viewport, next 6 enter.
  setNear([0, 1, 2, 3, 4, 5], false);
  setNear([6, 7, 8, 9, 10, 11], true);
  await waitFor(() =>
    expect(container.querySelectorAll("iframe")).toHaveLength(6),
  );
  const readsBeforeHide = htmlReads;
  expect(readsBeforeHide).toBeGreaterThan(readsBeforeScroll);

  // Leave the ticket (Visibility hidden): every iframe unmounts immediately.
  rerender(view(true));
  expect(container.querySelectorAll("iframe")).toHaveLength(0);

  // Return to the ticket: the near 6 remount from kept state without re-reading HTML.
  rerender(view(false));
  await waitFor(() =>
    expect(container.querySelectorAll("iframe")).toHaveLength(6),
  );
  expect(htmlReads).toBe(readsBeforeHide);
});

test("a report's frame stays where the engine can't tell far away from just out of its pane", async () => {
  const arrive = viewport({ scrollMargin: false });
  const container = await reportCard("kept-report", arrive);
  arrive(false);
  expect(container.querySelector("iframe")).toBeTruthy();
});

test("a grid report covers its preview frame as the track resizes", async () => {
  const arrive = viewport();
  let resizeTo: ((width: number, height: number) => void) | undefined;
  const observe = vi.fn();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(
        callback: (entries: Pick<ResizeObserverEntry, "contentRect">[]) => void,
      ) {
        resizeTo = (width, height) =>
          callback([{ contentRect: new DOMRect(0, 0, width, height) }]);
      }
      observe = observe;
      disconnect() {}
    },
  );
  const file = stored("grid-report", "report.html");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_html") return "<h1>Report</h1>";
    return null;
  });
  const { container } = render(
    <ul className="file-grid">
      <li>
        <AttachmentCard file={file} onOpen={() => {}} />
      </li>
    </ul>,
  );
  arrive();
  await waitFor(() => expect(container.querySelector("iframe")).toBeTruthy());
  const report = container.querySelector("iframe")!;

  resizeTo?.(196, 122.5);
  expect(report.style.transform).toBe("scale(0.153125)");
  expect(observe).toHaveBeenCalledWith(report.parentElement);

  resizeTo?.(224, 141);
  expect(report.style.transform).toBe("scale(0.17625)");
  expect(container.querySelector("iframe")).toBe(report);
});

test("a report that can't show, a failed read, a large report or a missing file keep the tile", async () => {
  const arrive = viewport();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    const id = (args as { id: string }).id;
    if (id === "empty") return "<html><body></body></html>";
    throw new Error("unreadable");
  });
  const { container } = render(
    <>
      <AttachmentCard file={stored("empty", "empty.html")} onOpen={() => {}} />
      <AttachmentCard file={stored("bad", "bad.html")} onOpen={() => {}} />
      <AttachmentCard
        file={stored("big", "big.html", 3 * 1048576)}
        onOpen={() => {}}
      />
      <AttachmentCard
        file={stored("away", "away.html")}
        storage={{ id: "away", state: "not_downloaded", progress: null }}
        onOpen={() => {}}
      />
    </>,
  );
  arrive();
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_html", {
      workspace: "workspace",
      id: "bad",
    }),
  );
  await act(async () => {});
  expect(container.querySelector("iframe")).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_html",
    expect.objectContaining({ id: "big" }),
  );
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_html",
    expect.objectContaining({ id: "away" }),
  );
  expect(screen.getAllByRole("button")).toHaveLength(4);
});

test("measured, a cut name keeps the end of its second line and its first line stays whole", () => {
  // Seven pixels a letter: 21 letters fit a line of the card.
  const measure = (text: string) => text.length * 7;
  const name = "load-test-results-2026-11-25-checkout-captures-final.html";
  const fitted = fitName(name, measure);
  expect(fitted.cut).toBe(true);
  const [first, second] = fitted.lines!;
  expect(first).toBe("load-test-results-");
  expect(name.startsWith(first)).toBe(true);
  // The cut falls between words: the kept end starts at a word, whole.
  expect(second.endsWith("…final.html")).toBe(true);
  expect(measure(second)).toBeLessThanOrEqual(154);
  // A name that fits in two lines is not cut at all.
  expect(fitName("refund-after-fix-before-merge.png", measure).cut).toBe(false);
});

test("a wide-script name keeps its end from the second line, and the cut line still fits", () => {
  // CJK letters are twice as wide: 11 fit a line of the card.
  const measure = (text: string) =>
    [...text].reduce((sum, c) => sum + (c.charCodeAt(0) > 255 ? 14 : 7), 0);
  // 23 distinct letters: the first line takes 11, the other 12 do not fit under it.
  const name = Array.from({ length: 23 }, (_, i) =>
    String.fromCharCode(0x4e00 + i),
  ).join("");
  const fitted = fitName(name, measure);
  expect(fitted.cut).toBe(true);
  const [first, second] = fitted.lines!;
  const rest = name.slice(first.length);
  expect(measure(second)).toBeLessThanOrEqual(154);
  // Nothing of line one is repeated on line two.
  const [head, end] = second.split("…") as [string, string];
  expect(rest.startsWith(head) && rest.endsWith(end)).toBe(true);
  expect(head.length + end.length).toBeLessThan(rest.length);
});

test("a PDF's still is its first page as paper, and the caption gains the page count", async () => {
  const arrive = viewport();
  const file = stored("pdf", "refunds.pdf", 1.1 * 1048576);
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : new Uint8Array([37, 80, 68, 70]),
  );
  const pdf = pdfDocument(getDocument, 12);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
    "data:image/png;base64,AAAA",
  );
  render(<AttachmentCard file={file} onOpen={() => {}} />);
  // The tile and the plain caption come first; nothing is read until it is near.
  expect(screen.getByText("PDF · 1.1 MB")).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("attachment_pdf", expect.anything());
  arrive();
  const paper = await screen.findByRole("presentation", { hidden: true });
  expect(paper.getAttribute("src")).toBe("data:image/png;base64,AAAA");
  expect(paper.hasAttribute("data-paper")).toBe(true);
  expect(screen.getByText("PDF · 12 pages · 1.1 MB")).toBeTruthy();
  // Only the first page is drawn, small, and the parsed file is let go.
  expect(pdf.getPage).toHaveBeenCalledExactlyOnceWith(1);
  expect(pdf.draw).toHaveBeenCalledTimes(1);
  expect(pdf.viewport).toHaveBeenLastCalledWith({ scale: 240 / 612 });
  expect(pdf.destroy).toHaveBeenCalled();
});

test("a PDF that could not be read is tried again, and nothing is asked before availability is known", async () => {
  const arrive = viewport();
  const file = stored("later", "later.pdf");
  let here = false;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (!here) throw new Error("not downloaded yet");
    return new Uint8Array([37, 80, 68, 70]);
  });
  pdfDocument(getDocument, 2);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
    "data:image/png;base64,AAAA",
  );
  // Before the first availability answer the file may not be here: no read at all.
  const first = render(
    <AttachmentCard file={file} storageKnown={false} onOpen={() => {}} />,
  );
  arrive();
  await act(async () => {});
  expect(invoke).not.toHaveBeenCalledWith("attachment_pdf", expect.anything());
  // Known and present, but the read fails: the tile stays...
  first.rerender(<AttachmentCard file={file} onOpen={() => {}} />);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_pdf", expect.anything()),
  );
  await act(async () => {});
  expect(first.container.querySelector("img")).toBeNull();
  first.unmount();
  // ...and when the file is here, the next card for it draws its page.
  here = true;
  render(<AttachmentCard file={file} onOpen={() => {}} />);
  arrive();
  const paper = await screen.findByRole("presentation", { hidden: true });
  expect(paper.hasAttribute("data-paper")).toBe(true);
});

test("a PDF that can't render, is large or isn't here keeps the tile", async () => {
  const arrive = viewport();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : new Uint8Array([37, 80, 68, 70]),
  );
  const destroy = vi.fn().mockResolvedValue(undefined);
  getDocument.mockImplementation(() => ({
    promise: Promise.reject(new Error("corrupt PDF")),
    destroy,
  }));
  const { container } = render(
    <>
      <AttachmentCard file={stored("bad", "locked.pdf")} onOpen={() => {}} />
      <AttachmentCard
        file={stored("big", "scan.pdf", 9 * 1048576)}
        onOpen={() => {}}
      />
      <AttachmentCard
        file={stored("away", "away.pdf")}
        storage={{ id: "away", state: "not_downloaded", progress: null }}
        onOpen={() => {}}
      />
    </>,
  );
  arrive();
  await waitFor(() => expect(destroy).toHaveBeenCalledTimes(1));
  await act(async () => {});
  expect(container.querySelector("img")).toBeNull();
  for (const id of ["big", "away"])
    expect(invoke).not.toHaveBeenCalledWith(
      "attachment_pdf",
      expect.objectContaining({ id }),
    );
  expect(screen.getByText("PDF · 4 KB")).toBeTruthy();
  expect(screen.getAllByRole("button")).toHaveLength(3);
});

test("leaving a PDF card cancels its pending render and the next visit tries again", async () => {
  const arrive = viewport();
  const file = stored("pending-pdf", "pending.pdf");
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : new Uint8Array([37, 80, 68, 70]),
  );
  const pending = deferred<void>();
  const first = pdfDocument(getDocument, 12, pending.promise);
  const png = vi
    .spyOn(HTMLCanvasElement.prototype, "toDataURL")
    .mockReturnValue("data:image/png;base64,AAAA");
  const card = <AttachmentCard file={file} onOpen={() => {}} />;
  const { unmount } = render(card);
  arrive();
  await waitFor(() => expect(first.draw).toHaveBeenCalledTimes(1));
  unmount();
  try {
    await waitFor(() => expect(first.cancel).toHaveBeenCalledTimes(1));
    expect(first.destroy).toHaveBeenCalledTimes(1);
    await act(async () => pending.resolve());
    expect(png).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith(
      "record_attachment_pdf_pages",
      expect.anything(),
    );

    const revisit = pdfDocument(getDocument, 12);
    render(card);
    arrive();
    expect(await screen.findByText("PDF · 12 pages · 4 KB")).toBeTruthy();
    expect(revisit.draw).toHaveBeenCalledTimes(1);
  } finally {
    pending.resolve();
    png.mockRestore();
  }
});

test("revisiting a PDF reuses its thumbnail until the payload is replaced", async () => {
  const arrive = viewport();
  const file = stored("pdf-cache", "report.pdf");
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "attachment_workspace_id"
      ? "workspace"
      : new Uint8Array([37, 80, 68, 70]),
  );
  const original = pdfDocument(getDocument, 25);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
    "data:image/png;base64,AAAA",
  );
  const card = <AttachmentCard file={file} onOpen={() => {}} />;
  const first = render(card);
  arrive();
  expect(await screen.findByText("PDF · 25 pages · 4 KB")).toBeTruthy();
  first.unmount();

  const replacement = pdfDocument(getDocument, 1);
  const revisit = render(card);
  arrive();
  expect(await screen.findByText("PDF · 25 pages · 4 KB")).toBeTruthy();
  expect(original.getPage).toHaveBeenCalledExactlyOnceWith(1);
  expect(replacement.getPage).not.toHaveBeenCalled();

  revisit.rerender(
    <AttachmentCard
      file={{ ...file, locator: "pdf-cache/replacement/report.pdf" }}
      onOpen={() => {}}
    />,
  );
  expect(await screen.findByText("PDF · 1 page · 4 KB")).toBeTruthy();
  expect(replacement.getPage).toHaveBeenCalledExactlyOnceWith(1);
});

test("cards that left before their turn do not hold up the one still waiting behind them", async () => {
  const arrive = viewport();
  const releases = new Map<string, () => void>();
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === "attachment_workspace_id")
      return Promise.resolve("workspace");
    const { id } = args as { id: string };
    // Only the report reads wait; anything else a card asks answers at once.
    if (command !== "attachment_html") return Promise.resolve(null);
    return new Promise((resolve) =>
      releases.set(id, () => resolve("<h1>Report</h1>")),
    );
  });
  const reads = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "attachment_html")
      .map(([, args]) => (args as { id: string }).id);
  const card = (id: string) => (
    <AttachmentCard
      key={id}
      file={stored(id, `${id}.html`)}
      onOpen={() => {}}
    />
  );
  const busy = ["busy-a", "busy-b", "busy-c", "busy-d"];
  const gone = ["gone-e", "gone-f", "gone-g", "gone-h"];
  const view = render(<>{[...busy, ...gone, "stays-i"].map(card)}</>);
  arrive();
  // Four reads run at a time; the other five wait their turn.
  await waitFor(() => expect(reads()).toEqual(busy));
  // As many waiting cards leave as there are turns (a ticket switch, a folded list).
  view.rerender(<>{[...busy, "stays-i"].map(card)}</>);
  await act(async () => {
    for (const id of busy) releases.get(id)!();
  });
  // The one left waiting is read, though the turns went first to cards that were gone.
  await waitFor(() => expect(reads()).toEqual([...busy, "stays-i"]));
  await act(async () => releases.get("stays-i")!());
});

test("a picture card asks for its file's facts once, not once for the still and once for Missing", async () => {
  const arrive = viewport();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    return info(stored("shot", "shot.png"));
  });
  render(
    <AttachmentCard file={stored("shot", "shot.png")} onOpen={() => {}} />,
  );
  arrive();
  await waitFor(() =>
    expect(document.querySelector("img.file-card-still")).not.toBeNull(),
  );
  const asked = (name: string) =>
    vi.mocked(invoke).mock.calls.filter(([command]) => command === name);
  expect(asked("attachment_preview")).toHaveLength(1);
  expect(asked("attachment_workspace_id")).toHaveLength(1);
});

test("a confirmed Missing caption survives a stale storage read until availability changes", async () => {
  const arrive = viewport();
  const file = stored("missing", "missing.txt");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    return { ...info(file, null), status: "missing" };
  });
  const card = (current: boolean, state: "downloaded" | "not_downloaded") => (
    <AttachmentCard
      file={file}
      storage={{ id: file.id, state, progress: null }}
      storageCurrent={current}
      onOpen={() => {}}
    />
  );
  const view = render(card(true, "downloaded"));
  arrive();
  await screen.findByText("Missing · 4 KB");
  vi.mocked(invoke).mockClear();

  view.rerender(card(false, "downloaded"));
  expect(screen.getByText("Missing · 4 KB")).toBeTruthy();
  expect(invoke).not.toHaveBeenCalled();

  view.rerender(card(true, "not_downloaded"));
  expect(screen.getByText("Not downloaded · 4 KB")).toBeTruthy();
  expect(screen.queryByText("Missing · 4 KB")).toBeNull();
});

test("a loaded still goes away while the file is not in this computer's storage, and returns with it", async () => {
  const arrive = viewport();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "attachment_workspace_id") return "workspace";
    return info(stored("shot", "shot.png"));
  });
  const card = (state: "downloaded" | "not_downloaded") => (
    <AttachmentCard
      file={stored("shot", "shot.png")}
      storage={{ id: "shot", state, progress: null }}
      onOpen={() => {}}
    />
  );
  const view = render(card("downloaded"));
  arrive();
  fireEvent.load(await screen.findByRole("presentation", { hidden: true }));
  view.rerender(card("not_downloaded"));
  expect(screen.queryByRole("presentation", { hidden: true })).toBeNull();
  view.rerender(card("downloaded"));
  const picture = await screen.findByRole("presentation", { hidden: true });
  fireEvent.load(picture);
  expect(picture.hidden).toBe(false);
});
