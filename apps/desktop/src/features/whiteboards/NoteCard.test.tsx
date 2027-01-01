// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { NoteCard } from "./NoteCard";

vi.mock("@/features/markdown/use-inline-image", () => ({
  useInlineImage: (uri: string) => ({ url: `data:,${uri}` }),
}));

vi.mock("@/features/attachments/AttachmentPlace", () => ({
  PlacePreview: ({ uri }: { uri: string }) => <p>Preview of {uri}</p>,
}));

const parsed = vi.fn();
vi.mock("react-markdown", async (real) => {
  const actual = await real<typeof import("react-markdown")>();
  return {
    ...actual,
    default: (props: Parameters<typeof actual.default>[0]) => {
      parsed();
      return actual.default(props);
    },
  };
});

afterEach(cleanup);

function draw(body: string, onOpenLink?: () => void, onCard?: () => void) {
  const { container } = render(
    <div onClick={onCard} onDoubleClick={onCard}>
      <NoteCard
        note={{
          id: "n1",
          board_id: "b",
          body,
          x: 0,
          y: 0,
          width: 240,
          color: null,
          created_at: "",
        }}
        selected={false}
        onOpenLink={onOpenLink}
      />
    </div>,
  );
  return container.querySelector(".wb-md")!;
}

it("draws pictures on top and one block for each written line", () => {
  const md = draw(
    "First **bold** line\nSecond line\n\n![High tide](ticketd://attachment/w/a)",
  );
  expect([...md.children].map((block) => block.tagName)).toEqual([
    "IMG",
    "P",
    "P",
  ]);
  expect(md.querySelector("img")!.getAttribute("src")).toContain("ticketd://");
});

it("draws Markdown, with links that do not take the card's click", () => {
  const md = draw(
    "**Sale**\n- one\n  - nested\n\n1. first\n\n*it* ~~gone~~ \\* <b>\n\n> quoted\n\n```\ncode\n```\n\n| a |\n|---|\n| 1 |\n\nhttps://kozomill.example/papers and [notes](https://example.com)",
  );
  expect(md.querySelector("[data-bold-only]")!.textContent).toBe("Sale");
  for (const selector of [
    "ul ul li",
    "ol li",
    "em",
    "del",
    "blockquote",
    "pre code",
    "table td",
  ])
    expect(md.querySelector(selector), selector).toBeTruthy();
  expect(md.textContent).toContain("it gone * <b>");
  expect(md.textContent).toContain("kozomill.example/papers and notes");
  expect(md.textContent).not.toContain("https://");
  expect(md.querySelector("a")).toBeNull();
});

it("does not parse an unchanged note again when its card is redrawn", () => {
  const note = {
    id: "n1",
    board_id: "b",
    body: "Gift box",
    x: 0,
    y: 0,
    width: 240,
    color: null,
    created_at: "",
  };
  const card = render(<NoteCard note={note} selected={false} />);
  parsed.mockClear();
  card.rerender(<NoteCard note={{ ...note, x: 40 }} selected />);
  expect(parsed).not.toHaveBeenCalled();
});

it("opens a recording from its link on a board without the card taking the click", () => {
  const body = "[recording.mp4](ticketd://attachment/w/a)";
  expect(draw(body).querySelector("button")).toBeNull();
  cleanup();

  const taken = vi.fn();
  draw(body, () => {}, taken);
  const link = screen.getByRole("button", { name: "recording.mp4" });
  fireEvent.click(link);
  fireEvent.doubleClick(link);
  expect(screen.getByText("Preview of ticketd://attachment/w/a")).toBeTruthy();
  expect(taken).not.toHaveBeenCalled();
});
