// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RecordLink } from "@/components/ui/record-link";
import {
  ExternalLinkMenu,
  RecordChipMenu,
} from "@/components/ui/record-link-menu";

const written = vi.hoisted(() => ({ text: [] as string[] }));
vi.mock("@/lib/clipboard", () => ({
  writeClipboard: async (text: string) => {
    written.text.push(text);
    return null;
  },
}));

afterEach(() => {
  cleanup();
  written.text = [];
});

function chip(onOpenBeside?: () => void) {
  const onOpen = vi.fn();
  render(
    <RecordChipMenu
      label="T-KQ12 actions"
      reference="T-KQ12"
      markdown="[T-KQ12](ticketd://ticket/T-KQ12)"
      onOpen={onOpen}
      onOpenBeside={onOpenBeside}
    >
      <RecordLink reference="T-KQ12" onClick={onOpen} />
    </RecordChipMenu>,
  );
  return onOpen;
}

test("a ticket chip offers Open, Open beside, Copy reference and Copy Markdown link", async () => {
  const beside = vi.fn();
  chip(beside);
  fireEvent.contextMenu(screen.getByRole("button", { name: "T-KQ12" }));
  const rows = await screen.findAllByRole("menuitem");
  expect(rows.map((row) => row.textContent)).toEqual([
    "Open↵",
    "Open beside",
    "Copy reference",
    "Copy Markdown link",
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: "Open beside" }));
  expect(beside).toHaveBeenCalledTimes(1);
});

test("Open beside is offered only where a place beside exists", async () => {
  chip();
  fireEvent.contextMenu(screen.getByRole("button", { name: "T-KQ12" }));
  await screen.findAllByRole("menuitem");
  expect(screen.queryByRole("menuitem", { name: "Open beside" })).toBeNull();
});

test("Copy Markdown link writes the link as a description writes it", async () => {
  chip();
  fireEvent.contextMenu(screen.getByRole("button", { name: "T-KQ12" }));
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Copy Markdown link" }),
  );
  await vi.waitFor(() =>
    expect(written.text).toEqual(["[T-KQ12](ticketd://ticket/T-KQ12)"]),
  );
});

test("an external link offers Open link and Copy link address", async () => {
  const onOpen = vi.fn();
  render(
    <ExternalLinkMenu href="https://example.com/a" onOpen={onOpen}>
      <a href="https://example.com/a">the page</a>
    </ExternalLinkMenu>,
  );
  fireEvent.contextMenu(screen.getByRole("link", { name: "the page" }));
  expect(
    (await screen.findAllByRole("menuitem")).map((row) => row.textContent),
  ).toEqual(["Open link↵", "Copy link address"]);
  // One group: no hairline between the two rows.
  expect(screen.queryAllByRole("separator")).toHaveLength(0);
  fireEvent.click(screen.getByRole("menuitem", { name: /^Open link/ }));
  expect(onOpen).toHaveBeenCalled();
});
