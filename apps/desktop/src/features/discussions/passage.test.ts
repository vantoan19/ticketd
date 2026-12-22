// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { findPassage, readSelection } from "./passage";

const root = (html: string) => {
  const element = document.createElement("div");
  element.innerHTML = html;
  document.body.append(element);
  return element;
};

const select = (start: Node, from: number, end: Node, to: number) => {
  const range = document.createRange();
  range.setStart(start, from);
  range.setEnd(end, to);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
};

afterEach(() => {
  window.getSelection()!.removeAllRanges();
  document.body.replaceChildren();
});

describe("passages in a rendered Document", () => {
  it("reads a selection across formatting with the text around it", () => {
    const element = root("<p>A charge is <strong>retried</strong> later.</p>");
    const paragraph = element.firstElementChild!;
    select(
      paragraph.childNodes[0]!,
      9,
      paragraph.childNodes[1]!.firstChild!,
      7,
    );
    expect(readSelection(element)).toEqual({
      quote: "is retried",
      prefix: "A charge ",
      suffix: " later.",
    });
  });

  it("ignores a selection outside the body", () => {
    const element = root("<p>Body</p>");
    const outside = root("<p>Elsewhere</p>");
    select(
      outside.firstChild!.firstChild!,
      0,
      outside.firstChild!.firstChild!,
      4,
    );
    expect(readSelection(element)).toBeNull();
  });

  it("finds the copy whose surroundings match, across element boundaries", () => {
    const element = root(
      "<p>Never retry once.</p><p>Always <em>retry</em> once more.</p>",
    );
    const range = findPassage(element, {
      quote: "retry once",
      prefix: "Always",
      suffix: "more.",
      occurrence: 0,
    });
    expect(range?.toString()).toBe("retry once");
    expect(range?.startContainer.parentElement?.tagName).toBe("EM");
  });

  it("finds nothing when the words are not on screen", () => {
    expect(
      findPassage(root("<p>Body</p>"), {
        quote: "gone",
        prefix: "",
        suffix: "",
        occurrence: 0,
      }),
    ).toBeNull();
  });
});
