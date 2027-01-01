// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import source from "../../../src-tauri/src/html_preview/parts.js?raw";

type Part = { tag: string; words: string; look: string; parent: number };
const previewParts = new Function(`${source}\nreturn previewParts;`)() as (
  doc: Document,
) => Part[];

beforeEach(() => {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 100, 20),
  );
});
afterEach(() => vi.restoreAllMocks());

test("a page is listed part by part, each in the one that holds it", () => {
  document.body.innerHTML = `
    <div><p>Total <b>$76</b></p><svg><path /></svg></div>
    <script>secret()</script>
    <input value="4242" placeholder="Card">`;
  const parts = previewParts(document);
  expect(parts.map(({ tag, parent }) => [tag, parent])).toEqual([
    ["div", -1],
    ["p", 0],
    ["b", 1],
    ["svg", 0],
    ["input", -1],
  ]);
  expect(parts[0]!.words).toBe("Total $76");
  expect(parts[4]!.words).toBe("4242 Card");
});

test("a change of look alone makes another part", () => {
  document.body.innerHTML = `<p style="color: rgb(0, 0, 0)">Pay</p>`;
  const [before] = previewParts(document);
  document.body.innerHTML = `<p style="color: rgb(9, 9, 9)">Pay</p>`;
  const [after] = previewParts(document);
  expect(after!.look).not.toBe(before!.look);
  expect(after!.words).toBe(before!.words);
});
