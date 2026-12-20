import { mockFileViewReads } from "@/test/bridge-defaults";
// @vitest-environment jsdom
import { registeredFileAvailability } from "@/test/bridge-defaults";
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
import type { Attachment, AttachmentHome } from "@/lib/api/attachments";
import { TestReads } from "@/lib/workspace-reads/testing";
import { AttachmentLibrary } from "./AttachmentLibrary";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (path: string) => path,
}));

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

const file = (id: string, name: string): Attachment => ({
  id,
  display_name: name,
  original_filename: `${id}.png`,
  kind: "local_snapshot",
  size_bytes: 1024,

  locator: `${id}/bytes/${id}.png`,
});
const before = file("before", "Before screenshot");
const after = file("after", "After screenshot");
const home: AttachmentHome = {
  kind: "ticket",
  id: "ticket",
  reference: "T-KQ12",
  title: "Review screenshots",
  status: "Done",
  plan: { id: "plan", name: "Release checklist", archived: true },
};
const row = (attachment: Attachment, owner: AttachmentHome | null) => ({
  attachment,
  family: "image",
  home: owner,
  used_in: owner ? 1 : 0,
  legacy_drafts_pending: false,
  pdf_pages: null,
  missing: false,
  opened: false,
  last_opened_at: null,
});

function serveFiles(hasHome = true) {
  mockFileViewReads(async (command, args) => {
    switch (command) {
      case "current_work_attachments":
        return {
          groups: [],
          current: 0,
          finished: 2,
          unused: 0,
          unused_size_bytes: 0,
        };
      case "browse_attachments":
        return [row(after, hasHome ? home : null)];
      case "search_attachments":
        return [
          {
            attachment: after,
            usage: {
              eligible: false,
              protections: [],
              legacy_drafts_pending: false,
            },
            related: false,
          },
        ];
      case "finished_attachments":
        return [row(after, home)];
      case "attachment_home_set":
        return hasHome ? [row(before, home), row(after, home)] : [];
      case "attachment_availability":
        return registeredFileAvailability(args, [before.id, after.id]);
      case "attachment_workspace_id":
        return "workspace";
      case "attachment_preview":
        return {
          attachment:
            args && "id" in args && args.id === before.id ? before : after,
          home: hasHome ? home : null,
          status: "available",
          media_type: "image/png",
          message: null,
          can_open: true,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      default:
        throw new Error(`Unexpected ${command}`);
    }
  });
}

async function openFromRecent() {
  fireEvent.click(await screen.findByRole("radio", { name: "Recent" }));
  fireEvent.click(
    await screen.findByRole("button", { name: after.display_name }),
  );
  await screen.findByRole("heading", { name: after.display_name });
}

test("Files remembers whether a file opens beside the list or at full width", async () => {
  serveFiles();
  const first = render(<AttachmentLibrary />, { wrapper: TestReads });
  await openFromRecent();
  fireEvent.click(screen.getByRole("button", { name: "View full width" }));
  expect(screen.queryByRole("radio", { name: "Recent" })).toBeNull();
  expect(
    screen.getByRole("button", { name: "Show the Files list" }),
  ).toBeTruthy();
  first.unmount();

  const reopened = render(<AttachmentLibrary />, { wrapper: TestReads });
  await openFromRecent();
  expect(screen.queryByRole("radio", { name: "Recent" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Show the Files list" }));
  expect(screen.getByRole("radio", { name: "Recent" })).toBeTruthy();
  expect(
    screen.getByRole("heading", { name: after.display_name }),
  ).toBeTruthy();
  reopened.unmount();

  render(<AttachmentLibrary />, { wrapper: TestReads });
  await openFromRecent();
  expect(screen.getByRole("button", { name: "View full width" })).toBeTruthy();
});

test("the full-width header, J and K, and the strip walk the complete home set", async () => {
  serveFiles();
  const openPlan = vi.fn();
  render(<AttachmentLibrary onOpenPlan={openPlan} />, { wrapper: TestReads });
  await openFromRecent();
  fireEvent.click(screen.getByRole("button", { name: "View full width" }));
  const browse = await screen.findByRole("group", { name: "Browse files" });
  await within(browse).findByText("2 of 2");
  const plan = await screen.findByRole("button", { name: "Release checklist" });
  const preview = screen.getByRole("region", { name: after.display_name });
  const ticket = within(preview).getByText(home.reference);
  expect(
    plan.compareDocumentPosition(ticket) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  fireEvent.click(plan);
  expect(openPlan).toHaveBeenCalledWith(home.plan?.id);

  const strip = screen.getByRole("group", { name: "File set" });
  const stripButtons = within(strip).getAllByRole<HTMLButtonElement>("button");
  expect(
    stripButtons.map((button) => button.getAttribute("aria-label")),
  ).toEqual([before.display_name, after.display_name]);
  const previous = () =>
    within(browse).getByRole<HTMLButtonElement>("button", {
      name: "Previous file",
    });
  const next = () =>
    within(browse).getByRole<HTMLButtonElement>("button", {
      name: "Next file",
    });
  const heading = (file: Attachment) =>
    screen.getByRole("heading", { name: file.display_name });

  expect(stripButtons[1]?.getAttribute("aria-current")).toBe("true");
  expect(next().disabled).toBe(true);
  expect(previous().disabled).toBe(false);
  fireEvent.keyDown(heading(after), { key: "j" });
  expect(heading(after)).toBeTruthy();

  fireEvent.click(previous());
  expect(heading(before)).toBeTruthy();
  expect(within(browse).getByText("1 of 2")).toBeTruthy();
  expect(previous().disabled).toBe(true);
  expect(next().disabled).toBe(false);
  fireEvent.keyDown(heading(before), { key: "k" });
  expect(heading(before)).toBeTruthy();

  fireEvent.click(next());
  expect(heading(after)).toBeTruthy();
  fireEvent.keyDown(heading(after), { key: "k" });
  expect(heading(before)).toBeTruthy();
  fireEvent.keyDown(heading(before), { key: "j" });
  expect(heading(after)).toBeTruthy();
  fireEvent.keyDown(heading(after), { key: "k" });
  expect(heading(before)).toBeTruthy();

  const last = within(strip).getByRole("button", { name: after.display_name });
  fireEvent.click(last);
  expect(heading(after)).toBeTruthy();
  expect(last.getAttribute("aria-current")).toBe("true");
});

test("a rename finishing after a file strip selection leaves the new file and editor in place", async () => {
  serveFiles();
  const serve = vi.mocked(invoke).getMockImplementation()!;
  let resolveRename!: (attachment: Attachment) => void;
  const saving = new Promise<Attachment>((resolve) => {
    resolveRename = resolve;
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "rename_attachment") return saving;
    if (command === "open_attachment") return;
    return serve(command, args);
  });
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await openFromRecent();
  fireEvent.click(screen.getByRole("button", { name: "View full width" }));
  const strip = await screen.findByRole("group", { name: "File set" });
  const pane = screen.getByRole("region", { name: "File preview" });
  async function startRename() {
    const more = await within(pane).findByRole("button", {
      name: "More actions",
    });
    fireEvent.keyDown(more, { key: "." });
    fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));
    return screen.findByRole("textbox", { name: "Display name" });
  }
  const displayName = "After with a new name";
  fireEvent.change(await startRename(), { target: { value: displayName } });
  fireEvent.click(screen.getByRole("button", { name: "Save name" }));
  expect(invoke).toHaveBeenCalledWith(
    "rename_attachment",
    expect.objectContaining({ id: after.id }),
  );

  const other = await within(strip).findByRole("button", {
    name: before.display_name,
  });
  fireEvent.click(other);
  await within(pane).findByRole("img", { name: before.display_name });
  expect(other.getAttribute("aria-current")).toBe("true");
  expect(await startRename()).toHaveProperty("value", before.display_name);
  await act(async () => resolveRename({ ...after, display_name: displayName }));
  expect(screen.getByRole("textbox", { name: "Display name" })).toHaveProperty(
    "value",
    before.display_name,
  );

  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(
    within(pane).getByRole("heading", { name: before.display_name }),
  ).toBeTruthy();
  fireEvent.click(within(pane).getByRole("button", { name: "Open file" }));
  expect(invoke).toHaveBeenCalledWith("open_attachment", { id: before.id });
});

test.each(["Finished work", "a saved link"])(
  "a file from %s keeps all files in its home",
  async (source) => {
    serveFiles();
    render(<AttachmentLibrary />, { wrapper: TestReads });
    if (source === "Finished work") {
      fireEvent.click(
        await screen.findByRole("button", { name: /Finished work/ }),
      );
    } else {
      fireEvent.click(screen.getByRole("button", { name: "Search files" }));
      fireEvent.change(
        screen.getByRole("searchbox", { name: "Search files" }),
        {
          target: { value: `<ticketd://attachment/workspace/${after.id}>` },
        },
      );
      await waitFor(() =>
        expect(invoke).toHaveBeenCalledWith("search_attachments", {
          query: expect.objectContaining({ search: after.id }),
        }),
      );
    }
    fireEvent.click(
      await screen.findByRole("button", { name: after.display_name }),
    );
    fireEvent.click(screen.getByRole("button", { name: "View full width" }));
    expect(await screen.findByText("2 of 2")).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("attachment_home_set", {
      id: after.id,
    });
  },
);

test("a file without a home has a one-file set", async () => {
  serveFiles(false);
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await openFromRecent();
  fireEvent.click(screen.getByRole("button", { name: "View full width" }));
  expect(await screen.findByText("1 of 1")).toBeTruthy();
  const strip = screen.getByRole("group", { name: "File set" });
  expect(
    within(strip)
      .getByRole("button", { name: after.display_name })
      .getAttribute("aria-current"),
  ).toBe("true");
});

test("a narrow Files panel takes turns even with full width preferred", async () => {
  let width = 879;
  const listeners = new Map<Element, () => void>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly callback: ResizeObserverCallback;
      constructor(callback: ResizeObserverCallback) {
        this.callback = callback;
      }
      observe(target: Element) {
        const notify = () =>
          this.callback(
            [
              {
                target,
                contentRect: new DOMRect(0, 0, width, 700),
                contentBoxSize: [],
                borderBoxSize: [],
                devicePixelContentBoxSize: [],
              },
            ],
            this,
          );
        listeners.set(target, notify);
        notify();
      }
      unobserve(target: Element) {
        listeners.delete(target);
      }
      disconnect() {}
    },
  );
  serveFiles();
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ openFiles: "expanded" }),
  );
  render(<AttachmentLibrary />, { wrapper: TestReads });
  await openFromRecent();

  expect(screen.queryByRole("region", { name: "Files" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Show the Files list" }),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: "View full width" })).toBeNull();
  expect(screen.queryByRole("group", { name: "File set" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Back to Files" }));
  expect(screen.getByRole("region", { name: "Files" })).toBeTruthy();
  expect(screen.queryByRole("region", { name: "File preview" })).toBeNull();
  const opener = screen.getByRole("button", { name: after.display_name });
  expect(document.activeElement).toBe(opener);

  fireEvent.click(opener);
  act(() => {
    width = 880;
    for (const notify of listeners.values()) notify();
  });
  expect(
    screen.getByRole("button", { name: "Show the Files list" }),
  ).toBeTruthy();
  expect(await screen.findByText("2 of 2")).toBeTruthy();
});
