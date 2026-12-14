// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { DuplicateAttachmentDialog } from "./DuplicateAttachmentDialog";

vi.mock("@/lib/api/attachments", () => ({
  attachments: {
    workspaceId: vi.fn(),
    duplicateGroups: vi.fn(),
    mergeDuplicateGroup: vi.fn(),
  },
}));
vi.mock("./AttachmentThumbnail", () => ({ AttachmentThumbnail: () => null }));

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  localStorage.clear();
});

const file = (id: string, display_name: string): Attachment => ({
  id,
  display_name,
  original_filename: display_name,
  kind: "local_snapshot",
  size_bytes: 2048,
  locator: id + "/bytes/" + display_name,
});
const newest = file("newest", "Retry banner.png");
const earlier = file("earlier", "Retry banner (v2).png");
const group = {
  key: "current-members",
  snapshot: "current-payloads",
  filename: "Retry banner.png",
  ticket_count: 2,
  plan_count: 1,
  files: [
    { attachment: newest, owner_label: "T-RL14", available: true },
    { attachment: earlier, owner_label: "T-RL9", available: true },
  ],
};

test("shows the newest candidate by default and retries an explicit group confirmation", async () => {
  vi.mocked(attachments.workspaceId).mockResolvedValue("workspace");
  vi.mocked(attachments.duplicateGroups)
    .mockResolvedValueOnce([group])
    .mockResolvedValueOnce([
      {
        ...group,
        key: "next-group",
        snapshot: "next-payloads",
        filename: "Request timing.csv",
        files: [
          {
            attachment: file("timing", "Request timing.csv"),
            owner_label: "T-RL14",
            available: true,
          },
          {
            attachment: file("timing-old", "Request timing (v2).csv"),
            owner_label: "T-RL9",
            available: true,
          },
        ],
      },
    ]);
  vi.mocked(attachments.mergeDuplicateGroup)
    .mockRejectedValueOnce(new Error("temporary failure"))
    .mockResolvedValueOnce([]);
  const merged = vi.fn();
  render(<DuplicateAttachmentDialog onClose={vi.fn()} onMerged={merged} />);
  const first = await screen.findByRole("radio", {
    name: /Retry banner\.png.*T-RL14/,
  });
  expect(first.getAttribute("aria-checked")).toBe("true");
  fireEvent.click(
    screen.getByRole("radio", { name: /Retry banner \(v2\)\.png.*T-RL9/ }),
  );
  expect(
    screen.getByText(
      "1 file becomes an older version of Retry banner (v2).png",
    ),
  ).toBeTruthy();
  expect(attachments.mergeDuplicateGroup).not.toHaveBeenCalled();
  const merge = screen.getByRole("button", { name: "Merge" });
  fireEvent.click(merge);
  await screen.findByText(/Couldn't merge the files/);
  const shortcut = merge.getAttribute("aria-keyshortcuts");
  expect(shortcut).toMatch(/^(Control|Meta)\+Enter$/);
  fireEvent.keyDown(screen.getByRole("radio", { name: /T-RL9/ }), {
    key: "Enter",
    ctrlKey: shortcut === "Control+Enter",
    metaKey: shortcut === "Meta+Enter",
  });
  await waitFor(() => expect(merged).toHaveBeenCalledOnce());
  const calls = vi.mocked(attachments.mergeDuplicateGroup).mock.calls;
  expect(calls[0]).toEqual([group.snapshot, earlier.id, expect.any(String)]);
  expect(calls[1]).toEqual(calls[0]);
  const dialog = screen.getByRole("dialog", { name: "Possible duplicates" });
  expect(
    await within(dialog).findByRole("radio", { name: /Request timing[.]csv/ }),
  ).toBeTruthy();
  const success = within(dialog).getByText(
    "Merged 1 file into Retry banner (v2).png",
  );
  expect(success.getAttribute("role")).toBe("status");
});

test("Cancel leaves files and dismissal state alone, while Not duplicates remembers the exact group", async () => {
  vi.mocked(attachments.workspaceId).mockResolvedValue("workspace");
  vi.mocked(attachments.duplicateGroups).mockResolvedValue([group]);
  const close = vi.fn();
  const open = () =>
    render(<DuplicateAttachmentDialog onClose={close} onMerged={vi.fn()} />);
  const first = open();
  await screen.findByRole("radio", { name: /T-RL14/ });
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(close).toHaveBeenCalled());
  expect(localStorage.length).toBe(0);
  first.unmount();

  const second = open();
  await screen.findByRole("radio", { name: /T-RL14/ });
  fireEvent.click(screen.getByRole("button", { name: "Not duplicates" }));
  await screen.findByText("No possible duplicates.");
  second.unmount();

  const third = open();
  await screen.findByText("No possible duplicates.");
  third.unmount();
  vi.mocked(attachments.workspaceId).mockResolvedValue("another-workspace");
  const other = open();
  expect(await screen.findByRole("radio", { name: /T-RL14/ })).toBeTruthy();
  other.unmount();

  vi.mocked(attachments.workspaceId).mockResolvedValue("workspace");
  vi.mocked(attachments.duplicateGroups).mockResolvedValue([
    { ...group, key: "changed-members" },
  ]);
  open();
  expect(await screen.findByRole("radio", { name: /T-RL14/ })).toBeTruthy();
  expect(attachments.mergeDuplicateGroup).not.toHaveBeenCalled();
});

test("an unavailable target cannot be selected or merged", async () => {
  vi.mocked(attachments.workspaceId).mockResolvedValue("workspace");
  vi.mocked(attachments.duplicateGroups).mockResolvedValue([
    {
      ...group,
      files: [{ ...group.files[0]!, available: false }, group.files[1]!],
    },
  ]);
  render(<DuplicateAttachmentDialog onClose={vi.fn()} onMerged={vi.fn()} />);
  const unavailable = await screen.findByRole<HTMLButtonElement>("radio", {
    name: /T-RL14.*Unavailable/,
  });
  expect(unavailable.disabled).toBe(true);
  expect(
    screen.getByRole("radio", { name: /T-RL9/ }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Merge" }).disabled,
  ).toBe(true);
  expect(attachments.mergeDuplicateGroup).not.toHaveBeenCalled();
});
