// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { pdfDocument } from "@/test/pdf-document";
import type { Attachment } from "@/lib/api/attachments";
import { bridgeDefault } from "@/test/bridge-defaults";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { pollWorkspaceChanges } from "@/lib/workspace-reads";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {},
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

const drawn = vi.hoisted(() => ({ rows: [] as string[] }));
vi.mock("./AttachmentRow", async (original) => {
  const real = await original<typeof import("./AttachmentRow")>();
  return {
    ...real,
    AttachmentRow: (props: Parameters<typeof real.AttachmentRow>[0]) => {
      drawn.rows.push(props.row.attachment.id);
      return real.AttachmentRow(props);
    },
  };
});

// Let the real adapter parse and render through the PDF.js boundary in jsdom.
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

function screenshot(id: string, name = id, size = 4096): Attachment {
  return {
    id,
    display_name: name,
    original_filename: `${id}.png`,
    size_bytes: size,
    kind: "local_snapshot",
    locator: `${id}/bytes/${id}.png`,
  };
}

function library(
  files: Attachment[],
  {
    availability = (ids) =>
      ids.map((id) => ({ id, state: "downloaded", progress: null })),
    home,
    status = () => "available",
  }: {
    availability?: (ids: string[]) => {
      id: string;
      state: string;
      progress: number | null;
    }[];
    home?: { id: string; title: string };
    status?: (id: string) => string;
  } = {},
) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "workspace_change_token") return 1;
    if (
      command === "attachment_browse_counts" ||
      command === "missing_attachments"
    )
      return bridgeDefault(command);
    if (command === "attachment_availability")
      return availability((args as { ids: string[] }).ids);
    if (command === "current_work_attachments")
      return {
        groups: [
          {
            plan: null,
            files: files.map((attachment) => ({
              attachment,
              family: "image",
              home: {
                kind: "ticket",
                id: home?.id ?? attachment.id,
                reference: `T-${home?.id ?? attachment.id}`,
                title: home?.title ?? attachment.display_name,
                status: "Todo",
                plan: null,
              },
              used_in: 1,
              legacy_drafts_pending: false,
              pdf_pages: null,
              opened: true,
              last_opened_at: "2026-11-28T00:00:00.000Z",
            })),
          },
        ],
        current: files.length,
        finished: 0,
        unused: 0,
        unused_size_bytes: 0,
      };
    if (command === "attachment_preview") {
      const { id } = args as { id: string };
      return {
        attachment: files.find((file) => file.id === id),
        status: status(id),
        media_type: status(id) === "available" ? "image/png" : null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    throw new Error(`Unexpected ${command}`);
  });
}

test("all 50 picture rows recover when their first load fails", async () => {
  library(
    Array.from({ length: 50 }, (_, index) =>
      screenshot(`picture-${index}`, `Screenshot ${index + 1}`),
    ),
  );
  const { container } = render(<AttachmentLibrary />, { wrapper: TestReads });
  const requested = new Set<string>();
  const answered = new WeakSet<HTMLImageElement>();
  let concurrent = 0;
  const protocol = new MutationObserver(() => {
    const requests = [...container.querySelectorAll("img")].filter(
      (image) => !answered.has(image),
    );
    concurrent = Math.max(concurrent, requests.length);
    for (const image of requests) {
      answered.add(image);
      const id = new URL(image.src).pathname.split("/")[2]!;
      if (!requested.has(id)) {
        // A workspace that is briefly closed reaches a passive image as an error event.
        requested.add(id);
        fireEvent.error(image);
      } else {
        fireEvent.load(image);
      }
    }
  });
  protocol.observe(container, { childList: true, subtree: true });
  try {
    fireEvent.click(
      await screen.findByRole("button", { name: "Show 42 more" }),
    );
    await screen.findByRole("button", { name: "Screenshot 50" });
    await waitFor(
      () =>
        expect(container.querySelectorAll("img:not([hidden])")).toHaveLength(
          50,
        ),
      { onTimeout: (failure) => failure },
    );
    expect(requested.size).toBe(50);
    expect(concurrent).toBeLessThanOrEqual(4);
  } finally {
    protocol.disconnect();
  }
});

function watchViewport() {
  const near = new Map<string, (isIntersecting?: boolean) => void>();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      private name: string | null | undefined;
      constructor(private callback: IntersectionObserverCallback) {}
      observe(element: Element) {
        const name = element.closest("button")?.getAttribute("aria-label");
        this.name = name;
        if (name)
          near.set(name, (isIntersecting = true) =>
            this.callback(
              [
                {
                  isIntersecting,
                  boundingClientRect: new DOMRect(0, 0, 48, 48),
                } as IntersectionObserverEntry,
              ],
              this as unknown as IntersectionObserver,
            ),
          );
      }
      disconnect() {
        if (this.name) near.delete(this.name);
      }
    },
  );

  return near;
}

test("pictures wait for the viewport and update when a visible file finishes downloading", async () => {
  const near = watchViewport();
  let downloaded = false;
  library(
    [
      screenshot("shot", "Screenshot"),
      screenshot("far", "Offscreen screenshot"),
    ],
    {
      availability: () => [
        {
          id: "shot",
          state: downloaded ? "downloaded" : "downloading",
          progress: downloaded ? null : 40,
        },
        { id: "far", state: "downloaded", progress: null },
      ],
      status: (id) =>
        id === "shot" && !downloaded ? "incomplete" : "available",
    },
  );
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: "Screenshot" });
  const offscreen = screen.getByRole("button", {
    name: "Offscreen screenshot",
  });
  await screen.findByRole("progressbar", { name: "Downloading Screenshot" });
  act(() => near.get("Screenshot")?.());
  expect(within(row).queryByRole("presentation", { hidden: true })).toBeNull();

  downloaded = true;
  await act(async () => signal.change());
  const loaded = await within(row).findByRole("presentation", { hidden: true });
  fireEvent.load(loaded);
  expect(loaded.hidden).toBe(false);
  expect(screen.getByRole("button", { name: "Screenshot" })).toBe(row);
  expect(
    within(offscreen).queryByRole("presentation", { hidden: true }),
  ).toBeNull();

  act(() => near.get("Offscreen screenshot")?.());
  const next = await within(offscreen).findByRole("presentation", {
    hidden: true,
  });
  fireEvent.load(next);
  expect(next.hidden).toBe(false);
});

test("only a row near the view asks whether its stored copy is still there", async () => {
  const near = watchViewport();
  library([
    screenshot("shown", "Visible screenshot"),
    screenshot("far", "Offscreen screenshot"),
  ]);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await screen.findByRole("button", { name: "Visible screenshot" });
  act(() => near.get("Visible screenshot")?.());
  const asked = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "missing_attachments")
      .map(([, args]) => args);
  await waitFor(() => expect(asked()).toEqual([{ ids: ["shown"] }]));
});

test("a row that leaves the view stops waiting for its picture, and keeps one it has", async () => {
  const near = watchViewport();
  library([
    screenshot("passed", "Passed screenshot"),
    screenshot("shown", "Visible screenshot"),
  ]);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const passed = await screen.findByRole("button", {
    name: "Passed screenshot",
  });
  const picture = () =>
    within(passed).queryByRole<HTMLImageElement>("presentation", {
      hidden: true,
    });
  act(() => near.get("Passed screenshot")?.());
  await waitFor(() => expect(picture()).not.toBeNull());
  act(() => near.get("Passed screenshot")?.(false));
  expect(picture()).toBeNull();
  // A change asks again for every picture still waited for: this one is not.
  await act(async () => signal.change());
  act(() => near.get("Visible screenshot")?.());
  const shown = screen.getByRole("button", { name: "Visible screenshot" });
  await within(shown).findByRole("presentation", { hidden: true });
  expect(picture()).toBeNull();

  act(() => near.get("Passed screenshot")?.());
  await waitFor(() => expect(picture()).not.toBeNull());
  fireEvent.load(picture()!);
  act(() => near.get("Passed screenshot")?.(false));
  expect(picture()?.hidden).toBe(false);
});

test("a storage check draws no row again but the one still waiting for its picture", async () => {
  const near = watchViewport();
  library([
    screenshot("shown", "Visible screenshot"),
    screenshot("waits", "New screenshot"),
    screenshot("far", "Offscreen screenshot"),
  ]);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const picture = async (name: string) => {
    const row = await screen.findByRole("button", { name });
    act(() => near.get(name)?.());
    return within(row).findByRole("presentation", { hidden: true });
  };
  fireEvent.load(await picture("Visible screenshot"));
  await picture("New screenshot");
  vi.mocked(invoke).mockClear();
  drawn.rows.length = 0;
  await act(async () => signal.change());
  expect(invoke).toHaveBeenCalledWith("attachment_availability", {
    ids: ["shown", "waits", "far"],
  });
  expect(new Set(drawn.rows)).toEqual(new Set(["waits"]));
});

// An <img> says once that it loaded. One that loaded while nobody listened left its row
// on the icon until the picture was given up and asked for again, ten seconds later.
test("a picture that arrives during a storage check is shown right after it", async () => {
  const near = watchViewport();
  library([screenshot("waits", "New screenshot")]);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: "New screenshot" });
  const picture = () =>
    within(row).queryByRole<HTMLImageElement>("presentation", {
      hidden: true,
    });
  act(() => near.get("New screenshot")?.());
  await waitFor(() => expect(picture()).not.toBeNull());
  const first = picture()!;

  const answer = vi.mocked(invoke).getMockImplementation()!;
  const checked = deferred<unknown>();
  vi.mocked(invoke).mockImplementation((command, args) =>
    command === "attachment_availability"
      ? checked.promise
      : answer(command, args),
  );
  await act(async () => signal.change());
  fireEvent.load(first);
  await act(async () =>
    checked.resolve([{ id: "waits", state: "downloaded", progress: null }]),
  );
  await waitFor(() => expect(picture()).not.toBeNull());
  if (picture() !== first) fireEvent.load(picture()!);
  expect(picture()?.hidden).toBe(false);
});

test("a hidden Files page does not read thumbnails until it is shown again", async () => {
  const near = watchViewport();
  library([
    screenshot("shown", "Visible screenshot"),
    screenshot("far", "Offscreen screenshot"),
  ]);
  const files = (active: boolean) => (
    <TestReads>
      <AttachmentLibrary active={active} />
    </TestReads>
  );
  const view = render(files(true));
  const shownRow = await screen.findByRole("button", {
    name: "Visible screenshot",
  });
  const offscreenRow = screen.getByRole("button", {
    name: "Offscreen screenshot",
  });
  act(() => near.get("Visible screenshot")?.());
  fireEvent.load(
    await within(shownRow).findByRole("presentation", { hidden: true }),
  );
  vi.mocked(invoke).mockClear();

  view.rerender(files(false));
  act(() => near.get("Offscreen screenshot")?.());
  await act(async () => {});
  expect(invoke).not.toHaveBeenCalledWith(
    "attachment_preview",
    expect.objectContaining({ id: "far" }),
  );
  expect(
    within(offscreenRow).queryByRole("presentation", { hidden: true }),
  ).toBeNull();

  view.rerender(files(true));
  const loaded = await within(offscreenRow).findByRole("presentation", {
    hidden: true,
  });
  expect(loaded).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith(
    "attachment_preview",
    expect.objectContaining({ id: "far" }),
  );
});

test("a failed Files storage check keeps the visible thumbnail and leaves a newly visible row unread", async () => {
  const near = watchViewport();
  const files = [
    screenshot("shown", "Visible screenshot"),
    screenshot("later", "New screenshot"),
  ];
  let available = true;
  library(files, {
    availability: () => {
      if (!available) throw new Error("Storage lookup unavailable");
      return files.map(({ id }) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    },
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const first = await screen.findByRole("button", {
    name: "Visible screenshot",
  });
  const next = screen.getByRole("button", { name: "New screenshot" });
  act(() => near.get("Visible screenshot")?.());
  const rendered = await within(first).findByRole("presentation", {
    hidden: true,
  });
  fireEvent.load(rendered);

  available = false;
  await act(async () => signal.change());
  await waitFor(() =>
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(
          ([command]) => command === "attachment_availability",
        ),
    ).toHaveLength(2),
  );
  await act(async () => near.get("New screenshot")?.());
  expect(first.querySelector("img")).toBe(rendered);
  expect(rendered.hidden).toBe(false);
  expect(next.querySelector("img")).toBeNull();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "attachment_preview"),
  ).toEqual([
    [
      "attachment_preview",
      { workspace: "workspace", id: "shown", staticOnly: true },
    ],
  ]);

  const failure = screen.getByRole("alert");
  expect(failure.textContent).toContain("check where the file is stored");
  available = true;
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  const recovered = await within(next).findByRole("presentation", {
    hidden: true,
  });
  fireEvent.load(recovered);
  expect(recovered.hidden).toBe(false);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("Retry resumes visible download progress after a failed shared poll", async ({
  onTestFinished,
}) => {
  vi.useFakeTimers();
  onTestFinished(() => {
    vi.useRealTimers();
  });
  let progress = 10;
  let failed = false;
  library(
    [
      screenshot("north"),
      screenshot("south"),
      screenshot("west"),
      screenshot("download", "Survey image"),
    ],
    {
      home: { id: "survey", title: "Survey evidence" },
      availability: (ids) => {
        if (failed && ids.includes("download"))
          throw new Error("Storage lookup unavailable");
        return ids.map((id) =>
          id === "download"
            ? { id, state: "downloading", progress }
            : { id, state: "downloaded", progress: null },
        );
      },
    },
  );
  render(
    <TestReads signal={pollWorkspaceChanges()}>
      <AttachmentLibrary />
    </TestReads>,
  );
  const tick = async (ms = 2000) => {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });
  };
  const percent = () =>
    screen
      .getByRole("progressbar", { name: "Downloading Survey image" })
      .getAttribute("aria-valuenow");
  await tick(0);
  const stack = screen.getByRole("button", {
    name: "Survey evidence, 4 files",
  });
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  await tick(0);
  expect(percent()).toBe("10");
  failed = true;
  await tick();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  expect(percent()).toBe("10");
  fireEvent.keyDown(stack, { key: "ArrowLeft" });
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  fireEvent.keyDown(stack, { key: "ArrowRight" });
  const retry = screen.getByRole("button", { name: "Retry" });
  expect(percent()).toBe("10");

  failed = false;
  progress = 45;
  await tick();
  expect(percent()).toBe("10");
  fireEvent.click(retry);
  await tick(0);
  expect(percent()).toBe("45");
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();

  progress = 80;
  await tick();
  expect(percent()).toBe("80");
});

test("oversized and unreadable pictures keep their family glyph", async () => {
  library(
    [
      screenshot("bytes", "Too many bytes", 6 * 1024 * 1024),
      screenshot("pixels", "Too many pixels"),
      screenshot("unreadable", "Unreadable"),
      screenshot("ordinary", "Ordinary screenshot"),
    ],
    {
      status: (id) =>
        id === "pixels"
          ? "too_large"
          : id === "unreadable"
            ? "unavailable"
            : "available",
    },
  );
  render(<AttachmentLibrary />, { wrapper: TestReads });
  const available = await screen.findByRole("button", {
    name: "Ordinary screenshot",
  });
  fireEvent.load(
    await within(available).findByRole("presentation", { hidden: true }),
  );
  for (const name of ["Too many bytes", "Too many pixels", "Unreadable"]) {
    const row = screen.getByRole("button", { name });
    expect(
      within(row).queryByRole("presentation", { hidden: true }),
    ).toBeNull();
    expect(row.querySelector("svg")).toBeTruthy();
  }
});

test.each([1, 25, 100, 1000])(
  "a %i-page PDF row loads only page one and shows the full page count",
  async (pages) => {
    const { getPage } = pdfDocument(getDocument, pages);
    const file = {
      ...screenshot(`release-pdf-${pages}`, "Release report"),
      original_filename: "report.pdf",
    };
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "attachment_pdf") return new Uint8Array([37, 80, 68, 70]);
      if (command === "attachment_availability")
        return [{ id: file.id, state: "downloaded", progress: null }];
      if (command === "current_work_attachments") {
        return {
          groups: [
            {
              plan: null,
              files: [
                {
                  attachment: file,
                  family: "pdf",
                  home: {
                    kind: "ticket",
                    id: "release",
                    reference: "T-RELEASE",
                    title: "Release",
                    status: "Todo",
                    plan: null,
                  },
                  used_in: 1,
                  legacy_drafts_pending: false,
                  pdf_pages: null,
                  opened: true,
                  last_opened_at: "2026-11-28T00:00:00.000Z",
                },
              ],
            },
          ],
          current: 1,
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      }
      return bridgeDefault(command);
    });
    const canvas = vi
      .spyOn(HTMLCanvasElement.prototype, "toDataURL")
      .mockReturnValue("data:image/png;base64,AAAA");
    try {
      render(<AttachmentLibrary />, { wrapper: TestReads });
      const row = await screen.findByRole("button", {
        name: "Release report",
        description: `PDF · ${pages} ${pages === 1 ? "page" : "pages"} · T-RELEASE`,
      });
      expect(
        within(row).getByRole("presentation", { hidden: true }),
      ).toBeTruthy();
      expect(invoke).toHaveBeenCalledWith("attachment_pdf", {
        workspace: "workspace",
        id: file.id,
      });
      expect(getPage.mock.calls).toEqual([[1]]);
    } finally {
      canvas.mockRestore();
    }
  },
);
