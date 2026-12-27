// @vitest-environment jsdom
import { fileLocatorSchema } from "@/lib/api/discussions";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  discussions,
  type Discussion,
  type FileLocator,
} from "@/lib/api/discussions";
import type { HtmlPlacing } from "@/features/attachments/HtmlStage";
import type { PdfPlacing } from "@/features/attachments/PdfStage";
import { returnToDiscussion } from "./return-to";
import { useFileDiscussions } from "./use-file-discussions";

vi.mock("@/lib/api/discussions", async (original) => ({
  ...(await original<typeof import("@/lib/api/discussions")>()),
  discussions: {
    seen: vi.fn(async () => {}),
    listFile: vi.fn(),
    startFile: vi.fn(),
    relocateFile: vi.fn(),
    thread: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
  },
}));

const pdfPlace: FileLocator = {
  kind: "pdf_region",
  page: 2,
  x: 1000,
  y: 2000,
  width: 500,
  height: 250,
  excerpt: "Retry automatically.",
};
const htmlPlace: FileLocator = {
  kind: "html_passage",
  page: "index.html",
  selector: "p:nth-of-type(1)",
  quote: "Retry automatically",
  heading: "Delivery",
  excerpt: "Retry automatically after three failures.",
};

function discussion(
  locator: FileLocator,
  patch: Partial<Discussion> = {},
): Discussion {
  const pinned = {
    revision_id: "r1",
    payload_id: "p1",
    filename: "report",
    locator,
  };
  return {
    id: "d1",
    source: { kind: "attachment", id: "f1" },
    anchor: null,
    file: { pinned, original: pinned, reviewed_available: true },
    anchor_state: { state: "attached", occurrence: 0 },
    resolved_at: null,
    created_at: "2026-12-22T10:00:00.000Z",
    updated_at: "2026-12-22T10:00:00.000Z",
    entry_count: 1,
    first_entry: null,
    outcomes: [],
    ...patch,
  };
}

let pdf: PdfPlacing | undefined;
let html: HtmlPlacing | undefined;

function Harness({ places }: { places: "pdf" | "html" | null }) {
  const comments = useFileDiscussions({
    fileId: "f1",
    shownLocator: "f1/bytes/report",
    picture: false,
    places,
  });
  useEffect(() => {
    pdf = comments.pdf;
    html = comments.html;
  });
  return (
    <>
      {comments.button}
      {[1, 2].map((page) => (
        <div key={page} data-testid={`page-${page}`}>
          {comments.pdf?.overlay(page, page === 1)}
        </div>
      ))}
      {comments.panel}
    </>
  );
}

function listed(...items: Discussion[]) {
  vi.mocked(discussions.thread).mockImplementation(async (id) => ({
    discussion: items.find((item) => item.id === id)!,
    entries: [],
    next_offset: null,
  }));
  vi.mocked(discussions.listFile).mockResolvedValue({
    discussions: items,
    next_offset: null,
  });
}
const open = async (user: ReturnType<typeof userEvent.setup>) =>
  user.click(await screen.findByRole("button", { name: /^Discussion/ }));
const sent = () => vi.mocked(discussions.startFile).mock.calls[0]?.[1].locator;

beforeEach(() => {
  vi.resetAllMocks();
  listed();
  vi.mocked(discussions.startFile).mockResolvedValue(discussion(pdfPlace));
  vi.mocked(discussions.relocateFile).mockResolvedValue(discussion(pdfPlace));
  pdf = undefined;
  html = undefined;
});
afterEach(cleanup);

test("a PDF region picked by keyboard is sent with its page and words", async () => {
  const user = userEvent.setup();
  render(<Harness places="pdf" />);
  await open(user);
  const excerpt = vi.fn().mockResolvedValue("Words there");
  act(() => pdf!.onReader({ excerpt }));
  await user.click(screen.getByRole("button", { name: "Pick a region" }));
  // The first Enter shows the region it would pick.
  expect(screen.queryByTestId("draft-region")).toBeNull();
  await user.keyboard("{Enter}");
  expect(screen.getByTestId("draft-region")).toBeTruthy();
  await user.keyboard("{Enter}");
  expect(await screen.findByText("“Words there”")).toBeTruthy();
  await user.type(screen.getByLabelText("New comment"), "Why?");
  await user.click(screen.getByRole("button", { name: "Comment" }));

  expect(sent()).toEqual({
    kind: "pdf_region",
    page: 1,
    x: 4500,
    y: 4500,
    width: 1000,
    height: 1000,
    excerpt: "Words there",
  });
});

test("a PDF thread keeps its page and words, is drawn there and scrolls back", async () => {
  const user = userEvent.setup();
  listed(discussion(pdfPlace));
  render(<Harness places="pdf" />);
  await open(user);

  expect(screen.getByText("Page 2")).toBeTruthy();
  expect(screen.getByText("“Retry automatically.”")).toBeTruthy();
  expect(
    screen.getByTestId("page-2").querySelector("[aria-label='Pin 1']"),
  ).toBeTruthy();
  act(() => pdf!.onReader({ excerpt: vi.fn() }));
  await user.click(screen.getByRole("button", { name: "Show place" }));
  expect(pdf!.show).toEqual({ page: 2, y: 2125 });
  act(() => pdf!.onShown(false));
  expect(screen.getByRole("status").textContent).toContain(
    "Couldn’t find this place",
  );
});

test("an HTML passage is picked in the report and shown again on request", async () => {
  const user = userEvent.setup();
  render(<Harness places="html" />);
  await open(user);
  await user.click(screen.getByRole("button", { name: "Pick a place" }));
  expect(html!.picking).toBe(true);
  if (htmlPlace.kind !== "html_passage") throw new Error("not a passage");
  const { page, selector, quote, heading, excerpt } = htmlPlace;
  const place = { page, selector, quote, heading, excerpt };
  act(() => html!.onPicked(place));
  expect(html!.picking).toBe(false);
  await user.type(screen.getByLabelText("New comment"), "Why?");
  await user.click(screen.getByRole("button", { name: "Comment" }));
  expect(sent()).toEqual(htmlPlace);
});

test("a report without a pickable place says so", async () => {
  const user = userEvent.setup();
  render(<Harness places="html" />);
  await open(user);
  await user.click(screen.getByRole("button", { name: "Pick a place" }));
  act(() => html!.onPickEnded("unavailable"));
  expect(screen.getByRole("status").textContent).toContain(
    "Nothing to pick in this report",
  );
});

test("a changed or unpreviewable File keeps the reference and offers relocation", async () => {
  const user = userEvent.setup();
  listed(discussion(htmlPlace, { anchor_state: { state: "changed" } }));
  render(<Harness places={null} />);
  await open(user);

  expect(screen.getByText("Delivery")).toBeTruthy();
  expect(screen.getByText("“Retry automatically”")).toBeTruthy();
  expect(screen.getByText("File replaced")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Show place" })).toBeNull();
  expect(
    screen.getByRole("button", { name: "Move to picked place" }),
  ).toHaveProperty("disabled", true);
  await user.click(screen.getByRole("button", { name: "Move to whole File" }));
  expect(
    vi.mocked(discussions.relocateFile).mock.calls[0]?.[1].locator,
  ).toEqual({ kind: "whole" });
});

test("coming back from the Chat opens the thread and shows its place", async () => {
  listed(discussion(htmlPlace));
  render(<Harness places="html" />);
  act(() => returnToDiscussion({ sourceId: "f1", discussionId: "d1" }));
  await waitFor(() =>
    expect(html!.show).toEqual({
      page: "index.html",
      selector: "p:nth-of-type(1)",
      quote: "Retry automatically",
    }),
  );
  expect(
    screen.getByRole("complementary", { name: "Discussion" }),
  ).toBeTruthy();
});

test.each([
  ["html", htmlPlace],
  ["pdf", pdfPlace],
] as const)(
  "coming back to a replaced %s opens the thread without scrolling the new one",
  async (places, place) => {
    listed(discussion(place, { anchor_state: { state: "changed" } }));
    render(<Harness places={places} />);
    act(() => returnToDiscussion({ sourceId: "f1", discussionId: "d1" }));
    expect(await screen.findByText("File replaced")).toBeTruthy();
    expect((places === "html" ? html : pdf)!.show).toBeNull();
  },
);

test("coming back to a resolved discussion lists it, with or without a preview", async () => {
  const done = discussion(htmlPlace, {
    resolved_at: "2026-12-22T11:00:00.000Z",
  });
  vi.mocked(discussions.listFile).mockImplementation(async (_id, resolved) => ({
    discussions: resolved ? [done] : [],
    next_offset: null,
  }));
  render(<Harness places={null} />);
  act(() => returnToDiscussion({ sourceId: "f1", discussionId: "d1" }));
  expect(await screen.findByText("Delivery")).toBeTruthy();
});

test("the steps to a place survive reading the discussion", () => {
  const place = { ...htmlPlace, steps: [{ selector: "body > button" }] };
  expect(fileLocatorSchema.parse(place)).toEqual(place);
});
