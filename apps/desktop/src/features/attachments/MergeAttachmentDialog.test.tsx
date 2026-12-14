// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { MergeAttachmentDialog } from "./MergeAttachmentDialog";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

vi.mock("@/lib/api/attachments", () => ({
  attachments: { search: vi.fn(), merge: vi.fn() },
}));

vi.mock("./AttachmentThumbnail", () => ({ AttachmentThumbnail: () => null }));

const source: Attachment = {
  id: "old",
  display_name: "Banner (v2).png",
  original_filename: "Banner (v2).png",
  kind: "local_snapshot",
  size_bytes: 2048,
  locator: "old/bytes/Banner (v2).png",
};
const target: Attachment = {
  ...source,
  id: "new",
  display_name: "Banner.png",
  original_filename: "Banner.png",
  locator: "new/bytes/Banner.png",
};
const usage = { eligible: true, legacy_drafts_pending: false, protections: [] };
const result = {
  source_id: "old",
  target_id: "new",
  revision_id: "kept",
  workspace_generation: "workspace",
};

test("confirming a target retries the same merge after a failure", async () => {
  vi.mocked(attachments.search).mockResolvedValue(
    [source, target].map((attachment) => ({
      attachment,
      usage,
      related: false,
      opened: false,
      last_opened_at: null,
    })),
  );
  vi.mocked(attachments.merge)
    .mockRejectedValueOnce(new Error("temporary failure"))
    .mockResolvedValueOnce(result);
  const onMerged = vi.fn();
  render(
    <MergeAttachmentDialog
      source={source}
      onClose={vi.fn()}
      onMerged={onMerged}
    />,
  );

  const confirm = screen.getByRole<HTMLButtonElement>("button", {
    name: "Merge",
  });
  expect(confirm.disabled).toBe(true);
  fireEvent.click(await screen.findByRole("radio", { name: /Banner\.png/ }));
  const shortcut = confirm.getAttribute("aria-keyshortcuts");
  expect(shortcut).toMatch(/^(Control|Meta)\+Enter$/);
  fireEvent.click(confirm);
  await screen.findByText(/Couldn't merge the files/);
  expect(onMerged).not.toHaveBeenCalled();
  fireEvent.keyDown(screen.getByRole("searchbox", { name: "Merge into" }), {
    key: "Enter",
    ctrlKey: shortcut === "Control+Enter",
    metaKey: shortcut === "Meta+Enter",
  });
  await waitFor(() => expect(onMerged).toHaveBeenCalledWith(result, target));
  expect(attachments.merge).toHaveBeenCalledTimes(2);
  expect(vi.mocked(attachments.merge).mock.calls[0]).toEqual(
    vi.mocked(attachments.merge).mock.calls[1],
  );
});

test("search shows the owner of an eligible target after a page of unavailable matches", async () => {
  const row = (attachment: Attachment, missing = false) => ({
    attachment,
    missing,
    usage,
    related: false,
    opened: false,
    last_opened_at: null,
  });
  vi.mocked(attachments.search).mockImplementation(async ({ offset }) =>
    offset === 0
      ? Array.from({ length: 40 }, (_, index) =>
          row({ ...target, id: `candidate-${index}` }, true),
        )
      : [{ ...row(target), owner_label: "T-RL14" }],
  );
  render(
    <MergeAttachmentDialog
      source={source}
      onClose={vi.fn()}
      onMerged={vi.fn()}
    />,
  );

  const candidate = await screen.findByRole("radio", {
    name: /Banner\.png.*T-RL14/,
  });
  fireEvent.click(candidate);
  expect(candidate.getAttribute("aria-checked")).toBe("true");
  expect(attachments.search).toHaveBeenCalledWith(
    expect.objectContaining({ offset: 40, includeOwner: true }),
  );
});

test("changing the target search requires an explicit new selection", async () => {
  vi.mocked(attachments.search).mockImplementation(async ({ search }) =>
    search
      ? []
      : [
          {
            attachment: target,
            usage,
            related: false,
            opened: false,
            last_opened_at: null,
          },
        ],
  );
  vi.mocked(attachments.merge).mockClear();
  render(
    <MergeAttachmentDialog
      source={source}
      onClose={vi.fn()}
      onMerged={vi.fn()}
    />,
  );

  fireEvent.click(await screen.findByRole("radio", { name: /Banner\.png/ }));
  const confirm = screen.getByRole<HTMLButtonElement>("button", {
    name: "Merge",
  });
  expect(confirm.disabled).toBe(false);
  fireEvent.change(screen.getByRole("searchbox", { name: "Merge into" }), {
    target: { value: "something else" },
  });
  await screen.findByText("No matching files.");
  expect(confirm.disabled).toBe(true);
  expect(attachments.merge).not.toHaveBeenCalled();
});
