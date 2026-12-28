// @vitest-environment jsdom
import { useRef } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useEditorHash } from "./use-hash-tags";

afterEach(cleanup);

const tags = [
  { name: "paper", color: "teal" as const, grouped: false, used: true },
];
let before: string;
const remove = vi.fn();
const pick = vi.fn();

function Note() {
  const editor = useRef({ before: () => before, remove });
  const hash = useEditorHash(tags, [], editor, pick);
  return (
    <div
      data-testid="note"
      className="wb-note"
      onKeyDown={hash.keyDown}
      onKeyUp={(event) => hash.keyUp(event)}
      onInput={(event) => hash.typedIn(event.currentTarget)}
    >
      {hash.list}
    </div>
  );
}

it("removes nothing once the editor's caret has left the #word", () => {
  render(<Note />);
  const note = screen.getByTestId("note");
  const list = () => screen.queryByRole("listbox", { name: "Tags" });
  const type = () => {
    before = "Kraft #pa";
    fireEvent.input(note);
  };

  type();
  before = "Kraft #p";
  fireEvent.keyUp(note, { key: "ArrowLeft" });
  expect(list()).toBeNull();

  type();
  before = "Kr";
  fireEvent.pointerUp(note);
  expect(list()).toBeNull();

  type();
  before = "Kr";
  fireEvent.keyDown(note, { key: "Enter" });
  expect(remove).not.toHaveBeenCalled();
  expect(pick).not.toHaveBeenCalled();

  // A paste, with Ctrl let go before V, opens no list.
  before = "Kraft #pa";
  fireEvent.keyDown(note, { key: "v", ctrlKey: true });
  fireEvent.keyUp(note, { key: "v" });
  expect(list()).toBeNull();

  type();
  fireEvent.keyDown(note, { key: "Enter" });
  // The word and the space before it.
  expect(remove).toHaveBeenCalledWith(4);
  expect(pick).toHaveBeenCalledWith("paper");
});
