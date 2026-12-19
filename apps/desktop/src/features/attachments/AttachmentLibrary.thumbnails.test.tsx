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
import type { Attachment } from "@/lib/api/attachments";
import { bridgeDefault } from "@/test/bridge-defaults";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {},
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

// Let the real adapter parse and render through the PDF.js boundary in jsdom.
const { getPage, getDocument } = vi.hoisted(() => ({
  getPage: vi.fn(),
  getDocument: vi.fn(),
}));
vi.mock("pdfjs-dist/legacy/build/pdf.mjs", () => ({
  GlobalWorkerOptions: {},
  VerbosityLevel: { ERRORS: 0 },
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
    availability = () => [],
    status = () => "available",
  }: {
    availability?: () => {
      id: string;
      state: string;
      progress: number | null;
    }[];
    status?: (id: string) => string;
  } = {},
) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability") return availability();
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
                id: attachment.id,
                reference: `T-${attachment.id}`,
                title: attachment.display_name,
                status: "Todo",
                plan: null,
              },
              used_in: 1,
              legacy_drafts_pending: false,
              pdf_pages: null,
              missing: false,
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

test("all 50 picture rows recover after the media protocol is busy", async () => {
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
        // The native scheme's 503 reaches a passive image as an error event.
        requested.add(id);
        fireEvent.error(image);
      } else {
        fireEvent.load(image);
      }
    }
  });
  protocol.observe(container, { childList: true, subtree: true });
  try {
    await screen.findByRole("button", { name: "Screenshot 50" });
    await waitFor(
      () =>
        expect(container.querySelectorAll("img:not([hidden])")).toHaveLength(
          50,
        ),
      { onTimeout: (failure) => failure },
    );
    expect(requested.size).toBe(50);
    expect(concurrent).toBeLessThanOrEqual(2);
  } finally {
    protocol.disconnect();
  }
});

test("pictures wait for the viewport and update when a visible file finishes downloading", async () => {
  const near = new Map<string, () => void>();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(private callback: IntersectionObserverCallback) {}
      observe(element: Element) {
        const name = element.closest("button")?.getAttribute("aria-label");
        if (name)
          near.set(name, () =>
            this.callback(
              [{ isIntersecting: true } as IntersectionObserverEntry],
              this as unknown as IntersectionObserver,
            ),
          );
      }
      disconnect() {}
    },
  );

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
      ],
      status: (id) =>
        id === "shot" && !downloaded ? "incomplete" : "available",
    },
  );
  const view = render(
    <WorkspaceChangeProvider value={0}>
      <AttachmentLibrary />
    </WorkspaceChangeProvider>,
    { wrapper: TestReads },
  );
  const row = await screen.findByRole("button", { name: "Screenshot" });
  const offscreen = screen.getByRole("button", {
    name: "Offscreen screenshot",
  });
  await screen.findByRole("progressbar", { name: "Downloading Screenshot" });
  act(() => near.get("Screenshot")?.());
  expect(within(row).queryByRole("presentation", { hidden: true })).toBeNull();

  downloaded = true;
  view.rerender(
    <WorkspaceChangeProvider value={1}>
      <AttachmentLibrary />
    </WorkspaceChangeProvider>,
  );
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
    getPage.mockResolvedValue({
      getViewport: ({ scale }: { scale: number }) => ({
        width: 612 * scale,
        height: 792 * scale,
      }),
      cleanup: vi.fn(),
      render: () => ({ promise: Promise.resolve() }),
    });
    getDocument.mockReturnValue({
      promise: Promise.resolve({ numPages: pages, getPage }),
      destroy: vi.fn().mockResolvedValue(undefined),
    });
    const file = {
      ...screenshot(`release-pdf-${pages}`, "Release report"),
      original_filename: "report.pdf",
    };
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "attachment_workspace_id") return "workspace";
      if (command === "attachment_pdf") return new Uint8Array([37, 80, 68, 70]);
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
                  missing: false,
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
