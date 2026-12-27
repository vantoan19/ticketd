// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { BrowseTicket } from "@/lib/api/client";
import { BoardQuickLook } from "./BoardQuickLook";

vi.mock("@/features/attachments/attachment-still", () => ({
  useStill: () => null,
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const picture = (id: string): Attachment => ({
  id,
  display_name: id,
  original_filename: `${id}.png`,
  size_bytes: 1,
  kind: "local_snapshot",
  locator: `files/${id}.png`,
});

test("says when the other pictures could not be read, and reads them again", async () => {
  vi.spyOn(attachments, "forTicket")
    .mockRejectedValueOnce(new Error("no read"))
    .mockResolvedValue([picture("one"), picture("two")]);
  render(
    <BoardQuickLook
      ticket={{ reference: "T-KQ1", title: "Ticket" } as BrowseTicket}
      cover={{
        id: "one",
        display_name: "one",
        original_filename: "one.png",
        locator: "files/one.png",
        image_count: 2,
      }}
      onClose={vi.fn()}
      onOpenTicket={vi.fn()}
    />,
  );
  expect((await screen.findByRole("alert")).textContent).toContain(
    "load the other pictures",
  );
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));

  expect(await screen.findByText("1 of 2")).toBeTruthy();
});
