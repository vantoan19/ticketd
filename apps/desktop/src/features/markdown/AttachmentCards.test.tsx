// @vitest-environment jsdom
import { renderWithReads as render } from "@/test/render-with-reads";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { Visibility } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { MarkdownDocument } from "./MarkdownDocument";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (value: string) =>
    `http://attachment-media.localhost/${value}`,
}));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const log = {
  id: "log-1",
  display_name: "e2e-run-2026-11-25.log",
  original_filename: "e2e-run-2026-11-25.log",
  size_bytes: 2516582,
  kind: "local_snapshot" as const,
  locator: "log-1/bytes/e2e.log",
};
const report = {
  ...log,
  id: "report-1",
  display_name: "refund-e2e-report.html",
  original_filename: "refund-e2e-report.html",
  size_bytes: 190464,
};
const uri = (id: string) => `ticketd://attachment/workspace/${id}`;
function bridge() {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "resolve_attachment_uri") {
      const target = (args as { uri: string }).uri;
      return target.endsWith("report-1") ? report : log;
    }
    return null;
  });
}

test("a link alone on its line becomes a card; one in a sentence stays a link with its glyph", async () => {
  bridge();
  const source = [
    "The run is below, with the [e2e report](" +
      uri("report-1") +
      ") for details.",
    "",
    `[Run log](${uri("log-1")})`,
    "",
    `<${uri("report-1")}>`,
  ].join("\n");
  const { container } = render(
    <MarkdownDocument source={source} attachmentCards />,
  );
  // Alone on its line: a card, named by the authored label when it differs.
  await screen.findByText("Log · 2.4 MB");
  expect(screen.getByRole("button", { name: "Run log" })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "refund-e2e-report.html" }),
  ).toBeTruthy();
  // The row of cards is a block of its own, never inside a paragraph.
  const rows = container.querySelectorAll("[data-cards]");
  expect(rows).toHaveLength(2);
  for (const row of rows) {
    expect(row.localName).toBe("div");
    expect(row.querySelector("button")?.closest("p")).toBeNull();
  }
  // In a sentence: words stay, with the file family's glyph in front.
  const link = screen.getByRole("button", { name: "e2e report" });
  expect(link.closest("p")?.hasAttribute("data-cards")).toBe(false);
  await vi.waitFor(() =>
    expect(link.querySelector(".attachment-link-glyph svg")).toBeTruthy(),
  );
});

test("a card opens its exact reference without resolving the same File again", async () => {
  walkBridge();
  render(
    <MarkdownDocument source={`[Run log](${uri("log-1")})`} attachmentCards />,
  );
  await screen.findByText("Log · 2.4 MB");
  fireEvent.click(screen.getByRole("button", { name: "Run log" }));
  expect(
    await screen.findByRole("dialog", { name: log.display_name }),
  ).toBeTruthy();
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "resolve_attachment_uri"),
  ).toEqual([["resolve_attachment_uri", { uri: uri("log-1") }]]);
});

test("a kept link shows its label and opens the pinned byte target", async () => {
  const pinned = {
    ...log,
    kept_version: {
      id: "kept",
      filename: log.original_filename,
      size_bytes: log.size_bytes,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Review copy",
      current: false,
    },
  };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "resolve_attachment_uri") return pinned;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_preview")
      return {
        attachment: log,
        status: "available",
        media_type: "text/plain",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <MarkdownDocument source={`<${uri("log-1~kept")}>`} attachmentCards />,
  );
  const card = await screen.findByRole("button", { name: log.display_name });
  expect(within(card).getByText("Review copy")).toBeTruthy();
  fireEvent.click(card);
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("attachment_preview", {
      workspace: "workspace",
      id: "log-1~kept",
    }),
  );
});

test("mounted Markdown refreshes current files and keeps the pinned report and its label", async () => {
  const image = {
    ...log,
    id: "image-1",
    display_name: "retry.png",
    original_filename: "retry.png",
    size_bytes: 1024,
  };
  const pinned = {
    ...report,
    locator: "kept/bytes/report.html",
    kept_version: {
      id: "kept",
      filename: report.original_filename,
      size_bytes: report.size_bytes,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Review round 2",
      current: false,
    },
  };
  const replacement = "4ff1c842-a150-4eb0-be59-1ee179b60612";
  let generation = "first";
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const input = args as { id?: string; uri?: string };
    const target = input?.id ?? input?.uri?.split("/").at(-1);
    const base = target === image.id ? image : report;
    const directory =
      generation === "first" ? base.id : `revision-${base.id}-${replacement}`;
    const file =
      target === "report-1~kept"
        ? pinned
        : {
            ...base,
            locator: `${directory}/bytes/${base.original_filename}`,
          };
    if (command === "resolve_attachment_uri") return file;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_html")
      return `<p>${target === "report-1~kept" ? "kept" : generation} report</p>`;
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: target === image.id ? "available" : "unsupported",
        media_type: target === image.id ? "image/png" : null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  const source = [
    `<${uri(report.id)}>`,
    `[Review report](${uri("report-1~kept")})`,
    `![Retry banner](${uri(image.id)})`,
  ].join("\n\n");
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <MarkdownDocument source={source} attachmentCards />
    </TestReads>,
  );
  const currentCard = await screen.findByRole("button", {
    name: report.display_name,
  });
  const pinnedCard = await screen.findByRole("button", {
    name: "Review report",
  });
  const still = (card: HTMLElement) =>
    card.querySelector("iframe")?.getAttribute("srcdoc");
  const inlineImage = await screen.findByRole("img", { name: "Retry banner" });
  expect(inlineImage.getAttribute("src")).not.toContain("?payload=");
  await vi.waitFor(() => {
    expect(still(currentCard)).toContain("first report");
    expect(still(pinnedCard)).toContain("kept report");
  });

  const opener = screen.getByRole("button", { name: "Open Retry banner" });
  opener.focus();
  generation = "second";
  act(() => signal.change());

  await vi.waitFor(() => {
    expect(still(currentCard)).toContain("second report");
    expect(
      screen.getByRole("img", { name: "Retry banner" }).getAttribute("src"),
    ).toContain(`?payload=${replacement}`);
  });
  expect(still(pinnedCard)).toContain("kept report");
  expect(document.activeElement).toBe(opener);
  expect(within(pinnedCard).getByText("Review round 2")).toBeTruthy();
});

test("an inline image keeps its last readable payload when the link refresh fails", async () => {
  const image = {
    ...log,
    id: "image-1",
    original_filename: "report.png",
    locator: "image-1/bytes/report.png",
  };
  const signal = fakeChangeSignal();
  let linkUnavailable = false;
  const bridge = vi.mocked(invoke);
  bridge.mockImplementation(async (command) => {
    if (command === "resolve_attachment_uri") {
      if (linkUnavailable) throw new Error("Private native detail");
      return image;
    }
    if (command === "attachment_availability")
      return [{ id: image.id, state: "downloaded", progress: null }];
    if (command === "attachment_preview")
      return {
        attachment: image,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <TestReads signal={signal}>
      <MarkdownDocument source={`![Report](${uri(image.id)})`} />
    </TestReads>,
  );
  const shown = await screen.findByRole("img", { name: "Report" });

  linkUnavailable = true;
  await act(async () => signal.change());
  expect(screen.getByRole("img", { name: "Report" })).toBe(shown);
  const failure = await screen.findByRole("alert");
  expect(failure.textContent).toContain("Couldn't find the linked file");
  expect(screen.queryByText("Private native detail")).toBeNull();
  expect(
    bridge.mock.calls.filter(([command]) => command === "attachment_preview"),
  ).toHaveLength(1);

  linkUnavailable = false;
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(screen.getByRole("img", { name: "Report" })).toBe(shown);
});

test("without cards, a lone link stays an ordinary link and resolves nothing", () => {
  render(<MarkdownDocument source={`[Run log](${uri("log-1")})`} />);
  expect(
    screen.getByRole("button", { name: "Run log" }).className,
  ).not.toContain("file-card");
  expect(invoke).not.toHaveBeenCalled();
});

test("a reference that can't be resolved stays a link", async () => {
  vi.mocked(invoke).mockRejectedValue(new Error("another workspace"));
  const { container } = render(
    <MarkdownDocument source={`[Run log](${uri("gone")})`} attachmentCards />,
  );
  await vi.waitFor(() =>
    expect(container.querySelector(".file-card")).toBeNull(),
  );
  expect(screen.getByRole("button", { name: "Run log" })).toBeTruthy();
});

const notes = {
  ...log,
  id: "notes-1",
  display_name: "notes.txt",
  original_filename: "notes.txt",
  size_bytes: 1200,
};
function walkBridge() {
  const files = [log, report, notes];
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "resolve_attachment_uri") {
      const target = (args as { uri: string }).uri;
      const found = files.find((file) => target.endsWith(file.id));
      if (!found) throw new Error("another workspace");
      return found;
    }
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return files
        .filter(({ id }) => (args as { ids: string[] }).ids.includes(id))
        .map(({ id }) => ({ id, state: "downloaded", progress: null }));
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return {
        attachment: files.find((file) => file.id === id),
        status: "unavailable",
        media_type: null,
        can_open: false,
        message: "No preview in this test.",
      };
    }
    return null;
  });
}

test("Previous and Next walk the files of the text a card or link was opened from", async () => {
  walkBridge();
  const source = [
    `[Run log](${uri("log-1")})`,
    "",
    "The [report](" +
      uri("report-1") +
      ") shows it, and again the [same report](" +
      uri("report-1") +
      ").",
    "",
    "A [Document](ticketd://document/doc-1) and a [gone file](" +
      uri("gone") +
      ") are not files to walk.",
    "",
    `![Notes](${uri("notes-1")})`,
  ].join("\n");
  render(<MarkdownDocument source={source} attachmentCards />);
  await screen.findByText("Log · 2.4 MB");
  // Opened from a link in a sentence, the middle of three.
  fireEvent.click(screen.getByRole("button", { name: "report" }));
  const viewer = await screen.findByRole("dialog");
  expect(await screen.findByText("2 of 3")).toBeTruthy();
  fireEvent.keyDown(viewer, { key: "j" });
  expect(await screen.findByText("3 of 3")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /Next file/ }).hasAttribute("disabled"),
  ).toBe(true);
  fireEvent.keyDown(viewer, { key: "k" });
  fireEvent.keyDown(viewer, { key: "k" });
  expect(await screen.findByText("1 of 3")).toBeTruthy();
});

test("a text with one file opens it alone, without a position", async () => {
  walkBridge();
  render(
    <MarkdownDocument
      source={`[Run log](${uri("log-1")}) and [the log again](${uri("log-1")})`}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Run log" }));
  await screen.findByRole("dialog");
  expect(screen.queryByText(/ of \d/)).toBeNull();
  expect(screen.queryByRole("button", { name: /Next file/ })).toBeNull();
});

test("a card stays the same card when Replace rewrites its address, so the viewer and focus come back to it", async () => {
  bridge();
  const text = (id: string) => `[Run log](${uri(id)})`;
  const view = render(
    <MarkdownDocument source={text("log-1")} attachmentCards />,
  );
  await screen.findByText("Log · 2.4 MB");
  const card = screen.getByRole("button", { name: "Run log" });
  // The text is saved with the replacement's address while the viewer is still open.
  view.rerender(<MarkdownDocument source={text("report-1")} attachmentCards />);
  expect(screen.getByRole("button", { name: "Run log" })).toBe(card);
});

test("an open viewer keeps the file it opened on when the text under its card changes", async () => {
  walkBridge();
  const text = (id: string) => `[Run log](${uri(id)})`;
  const view = render(
    <MarkdownDocument source={text("log-1")} attachmentCards />,
  );
  await screen.findByText("Log · 2.4 MB");
  fireEvent.click(screen.getByRole("button", { name: "Run log" }));
  const viewer = await screen.findByRole("dialog");
  await within(viewer).findByText(log.display_name);
  // The text changes under the open viewer: the card now holds another reference.
  view.rerender(<MarkdownDocument source={text("report-1")} attachmentCards />);
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("resolve_attachment_uri", {
      uri: uri("report-1"),
    }),
  );
  expect(
    within(screen.getByRole("dialog")).queryByText(report.display_name),
  ).toBeNull();
  expect(
    within(screen.getByRole("dialog")).getByText(log.display_name),
  ).toBeTruthy();
});

test("a linked Markdown image keeps Retry outside its authored link", async () => {
  const href = "https://example.test/report";
  const image = {
    ...log,
    id: "image-1",
    original_filename: "report.png",
    locator: "image-1/bytes/report.png",
  };
  let failed = true;
  const bridge = vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "resolve_attachment_uri") {
      if (failed) throw new Error("The link lookup failed.");
      return image;
    }
    if (command === "attachment_availability")
      return [{ id: image.id, state: "downloaded", progress: null }];
    if (command === "attachment_preview")
      return {
        attachment: image,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <MarkdownDocument source={`[![Report](${uri(image.id)})](${href})`} />,
  );

  const link = await screen.findByRole("link", { name: "Report" });
  expect(link.getAttribute("href")).toBe(href);
  expect(within(link).queryByRole("button")).toBeNull();
  const failure = screen.getByRole("alert");
  expect(link.contains(failure)).toBe(false);

  failed = false;
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  expect(await within(link).findByRole("img", { name: "Report" })).toBeTruthy();
  expect(
    bridge.mock.calls.some(([command]) => command === "plugin:opener|open_url"),
  ).toBe(false);
});

test("two pictures and the opened kept viewer share one read of the same revision", async () => {
  const image = {
    ...log,
    id: "image-1",
    display_name: "review.png",
    original_filename: "review.png",
    locator: "image-1/bytes/review.png",
    kept_version: {
      id: "kept",
      filename: "review.png",
      size_bytes: log.size_bytes,
      first_saved_at: null,
      saved_at: null,
      author: null,
      label: "Reviewed",
      current: false,
    },
  };
  const address = uri("image-1~kept");
  const bridge = vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "resolve_attachment_uri") return image;
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability") return [];
    if (command === "attachment_preview")
      return {
        attachment: image,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <>
      <MarkdownDocument
        source={`![First review](${address})\n\nText between the pictures.\n\n![Second review](${address})`}
      />
      <Visibility hidden>
        <MarkdownDocument source={`![Hidden review](${address})`} />
      </Visibility>
    </>,
  );
  expect(await screen.findByRole("img", { name: "First review" })).toBeTruthy();
  expect(
    await screen.findByRole("img", { name: "Second review" }),
  ).toBeTruthy();
  expect(screen.queryByRole("img", { name: "Hidden review" })).toBeNull();
  const reads = () =>
    bridge.mock.calls.filter(([command]) => command === "attachment_preview");
  expect(reads()).toEqual([
    ["attachment_preview", { workspace: "workspace", id: "image-1~kept" }],
  ]);

  fireEvent.click(screen.getByRole("button", { name: "Open First review" }));
  const dialog = await screen.findByRole("dialog");
  expect(
    await within(dialog).findByRole("img", { name: image.display_name }),
  ).toBeTruthy();
  expect(reads()).toHaveLength(1);
});
