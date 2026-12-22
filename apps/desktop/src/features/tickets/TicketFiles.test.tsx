// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { IDBFactory } from "fake-indexeddb";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TicketFiles } from "./TicketFiles";
import { TestOpenTicket } from "@/features/tickets/open-ticket/testing";
import type { Ticket } from "@/lib/api/client";
import { FileCard } from "@/features/attachments/FileCard";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage = () => {};
  },
  convertFileSrc: (value: string) =>
    `http://attachment-media.localhost/${value}`,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
Element.prototype.scrollIntoView ??= () => {};

beforeEach(() => {
  vi.stubGlobal("indexedDB", new IDBFactory());
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const ticket = { reference: "T-KQ1", id: "t1", trashed: false } as Ticket;

const makeAttachment = (index: number, filename = `artifact-${index}.log`) => ({
  id: `f-${index}`,
  display_name: filename,
  original_filename: filename,
  size_bytes: 2048,
  kind: "local_snapshot",
  locator: `f-${index}/bytes/${filename}`,
});

test("the compact Files list shows the attachment thumbnail and announces its type and size", async () => {
  const file = makeAttachment(1, "Confirmation.png");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ticket_attachments") return [file];
    if (command === "document_context_links") return [[], []];
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_availability")
      return [{ id: file.id, state: "downloaded", progress: null }];
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
  render(
    <TestOpenTicket ticket={ticket}>
      <TicketFiles />
    </TestOpenTicket>,
  );
  fireEvent.click(await screen.findByRole("radio", { name: "List" }));

  const row = await screen.findByRole("button", {
    name: "Confirmation.png",
  });
  await waitFor(() => {
    expect(row.querySelector("img")?.getAttribute("src")).toBe(
      "http://attachment-media.localhost/workspace-test/f-1",
    );
  });
  expect(
    screen.getByRole("button", {
      name: "Confirmation.png",
      description: "PNG image · 2 KB",
    }),
  ).toBe(row);
});

test.each([8, 1001])(
  "TicketFiles checks only the visible cards before expanding %i attachments",
  async (count) => {
    const image = makeAttachment(1, `visible-${count}.png`);
    const files = Array.from({ length: count }, (_, index) =>
      index === 0 ? image : makeAttachment(index + 1),
    );
    const requested: string[] = [];
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "ticket_attachments") return files;
      if (command === "document_context_links") return [[], []];
      if (command === "attachment_workspace_id") return "workspace-test";
      if (command === "attachment_availability") {
        const ids = (args as { ids: string[] }).ids;
        requested.push(...ids);
        return ids.map((id) => ({
          id,
          state: id === image.id ? "downloaded" : "not_downloaded",
          progress: null,
        }));
      }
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
      <TestOpenTicket ticket={ticket}>
        <TicketFiles wide />
      </TestOpenTicket>,
    );
    const expand = await screen.findByRole("button", {
      name: `Show all ${count}`,
    });
    await screen.findAllByText("Not downloaded · 2 KB");
    expect(new Set(requested).size).toBe(3);
    expect([...new Set(requested)]).toEqual(["f-1", "f-2", "f-3"]);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "attachment_preview",
        expect.objectContaining({ id: image.id, staticOnly: true }),
      ),
    );
    if (count === 8) {
      requested.length = 0;
      fireEvent.click(expand);
      const last = screen.getByRole("button", { name: "artifact-8.log" });
      await waitFor(() =>
        expect(new Set(requested)).toEqual(
          new Set(files.slice(3).map(({ id }) => id)),
        ),
      );
      expect(last.hasAttribute("disabled")).toBe(false);
    }
  },
);

test("re-expanding a Ticket waits for refreshed storage before reading a hidden image", async () => {
  const signal = fakeChangeSignal();
  const image = makeAttachment(4, "hidden.png");
  const files = [
    makeAttachment(1),
    makeAttachment(2),
    makeAttachment(3),
    image,
  ];
  const held = deferred<void>();
  let remote = false;
  const preview = vi.fn();
  const recheck = vi.fn();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "ticket_attachments") return files;
    if (command === "document_context_links") return [[], []];
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_availability") {
      const { ids } = args as { ids: string[] };
      if (remote && ids.includes(image.id)) {
        recheck();
        await held.promise;
      }
      return ids.map((id) => ({
        id,
        state: !remote && id === image.id ? "downloaded" : "not_downloaded",
        progress: null,
      }));
    }
    if (command === "attachment_preview") {
      preview();
      return {
        attachment: image,
        status: "available",
        media_type: "image/png",
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    return null;
  });
  render(
    <TestOpenTicket ticket={ticket} signal={signal}>
      <TicketFiles wide />
    </TestOpenTicket>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Show all 4" }));
  await waitFor(() => expect(preview).toHaveBeenCalled());
  fireEvent.click(screen.getByRole("button", { name: "Show less" }));
  remote = true;
  preview.mockClear();
  await act(async () => signal.change());
  fireEvent.click(await screen.findByRole("button", { name: "Show all 4" }));
  await waitFor(() => expect(recheck).toHaveBeenCalled());
  expect(preview).not.toHaveBeenCalled();
  await act(async () => held.resolve());
  await waitFor(() =>
    expect(screen.getAllByText("Not downloaded · 2 KB")).toHaveLength(4),
  );
  expect(preview).not.toHaveBeenCalled();
});

test("FileCard renders full unbroken filename for 2-line overflow-wrap: anywhere clamp without middle truncation", () => {
  const longName =
    "load-test-results-2026-11-25-checkout-captures-final-verification.html";
  const { container } = render(
    <FileCard
      name={longName}
      caption="HTML report · 2 KB"
      glyph={<span aria-hidden="true" />}
      label="HTML"
      onOpen={() => {}}
    />,
  );
  const nameEl = container.querySelector(".file-card-name");
  expect(nameEl?.textContent).toBe(longName);
  expect(nameEl?.textContent).not.toContain("…");
});

test("TicketFiles provides a Grid | List toggle and opens AttachmentPreview from List mode with Esc close", async () => {
  const files = Array.from({ length: 6 }, (_, i) =>
    makeAttachment(i + 1, `evidence-trace-${i + 1}.log`),
  );
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "ticket_attachments") return files;
    if (command === "document_context_links") return [[], []];
    if (command === "attachment_workspace_id") return "workspace-test";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_preview") {
      const id = (args as { id: string }).id;
      return {
        attachment: files.find((f) => f.id === id) ?? files[0],
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    }
    return null;
  });

  render(
    <TestOpenTicket ticket={ticket}>
      <TicketFiles wide />
    </TestOpenTicket>,
  );

  const toggle = await screen.findByRole("radiogroup", { name: "Files view" });
  const gridRadio = within(toggle).getByRole("radio", { name: "Grid" });
  const listRadio = within(toggle).getByRole("radio", { name: "List" });
  expect(gridRadio.getAttribute("aria-checked")).toBe("true");
  expect(listRadio.getAttribute("aria-checked")).toBe("false");

  const gridList = screen.getByRole("list", { name: "Files" });
  expect(gridList.getAttribute("data-view")).toBe("grid");
  expect(within(gridList).getAllByRole("listitem")).toHaveLength(3);

  fireEvent.click(listRadio);
  expect(listRadio.getAttribute("aria-checked")).toBe("true");
  expect(gridList.getAttribute("data-view")).toBe("list");
  // List view shows up to 5 items before Show all N.
  expect(within(gridList).getAllByRole("listitem")).toHaveLength(5);
  expect(screen.getByRole("button", { name: "Show all 6" })).toBeTruthy();

  const row = screen.getByRole("button", { name: "evidence-trace-2.log" });
  row.focus();
  fireEvent.click(row);
  const dialog = await screen.findByRole("dialog", {
    name: "evidence-trace-2.log",
  });
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(document.activeElement).toBe(row);
});

test("the populated Files header opens the attachment picker", async () => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "ticket_attachments") return [makeAttachment(1)];
    if (command === "document_context_links") return [[], []];
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    return null;
  });
  render(
    <TestOpenTicket ticket={ticket}>
      <TicketFiles />
    </TestOpenTicket>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Add files" }));
  expect(
    await screen.findByRole("dialog", { name: "Attach to T-KQ1" }),
  ).toBeTruthy();
});

test("mat-framed FileCard and ticket-files-grid CSS preserve 10/4/6 concentric geometry and 3px unclipped focus margin", () => {
  const fileCardCss = readFileSync(
    join(__dirname, "..", "attachments", "file-card.css"),
    "utf8",
  );
  const fileCardRoles = readFileSync(
    join(
      __dirname,
      "..",
      "..",
      "components",
      "ui",
      "surface-roles",
      "attachments-file-card.css",
    ),
    "utf8",
  );
  const ticketFilesCss = readFileSync(
    join(__dirname, "ticket-files.css"),
    "utf8",
  );

  expect(fileCardRoles).toContain("border-radius: var(--radius-sheet)");
  expect(fileCardRoles).toContain("background: var(--sheet)");
  expect(fileCardRoles).toContain("border-radius: var(--radius)");
  expect(fileCardCss).toContain("padding: 4px 4px 0");
  expect(fileCardCss).toContain("aspect-ratio: 16 / 10");
  expect(fileCardCss).toContain("overflow-wrap: anywhere");
  expect(ticketFilesCss).toContain("padding: 3px");
  expect(ticketFilesCss).toContain("margin: -3px");
});
