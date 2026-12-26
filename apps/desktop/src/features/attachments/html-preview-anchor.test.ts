// @vitest-environment jsdom
import { beforeEach, expect, test, vi } from "vitest";
import source from "../../../src-tauri/src/html_preview/anchor.js?raw";

type Place = {
  selector: string;
  quote: string;
  heading: string;
  excerpt: string;
};
type Anchors = {
  blocks: () => Element[];
  describe: (target: Element | Range) => Place | null;
  find: (place: { selector: string; quote: string }) => Element | null;
};
type Picker = {
  start: () => void;
  stop: () => void;
  show: (place: { selector: string; quote: string }) => boolean;
};
const [previewAnchors, previewPicker] = new Function(
  `${source}\nreturn [previewAnchors, previewPicker];`,
)() as [
  (doc: Document) => Anchors,
  (
    doc: Document,
    options: {
      send: (type: string, fields?: object) => void;
      trusted: () => boolean;
    },
  ) => Picker,
];

const REPORT = `
  <h1>Delivery</h1>
  <p>Messages are sent once.</p>
  <h2 id="retries">Retries</h2>
  <p>Retry   automatically
     after <em>three</em> failures.</p>
  <ul><li>Stop after a day</li></ul>
  <div>Loose words <script>secret()</script></div>`;

beforeEach(() => {
  document.body.innerHTML = REPORT;
});

const second = () => document.querySelectorAll("p")[1]!;

test("an element is described by a selector, its words, the heading above and its text", () => {
  const place = previewAnchors(document).describe(second())!;
  expect(document.querySelector(place.selector)).toBe(second());
  expect(place.quote).toBe("Retry automatically after three failures.");
  expect(place.heading).toBe("Retries");
  expect(place.excerpt).toBe("Retry automatically after three failures.");
});

test("a text selection keeps the selected words with the block around them", () => {
  const range = document.createRange();
  range.selectNodeContents(document.querySelector("em")!);
  const place = previewAnchors(document).describe(range)!;
  expect(place.quote).toBe("three");
  expect(place.excerpt).toBe("Retry automatically after three failures.");
  expect(document.querySelector(place.selector)).toBe(second());
});

test("the keyboard can step through every readable block", () => {
  const tags = previewAnchors(document)
    .blocks()
    .map((block) => block.tagName);
  expect(tags).toEqual(["H1", "P", "H2", "P", "LI", "DIV"]);
});

test("a place is found again, moved only when its words are unique, else not at all", () => {
  const anchors = previewAnchors(document);
  const place = anchors.describe(second())!;
  expect(anchors.find(place)).toBe(second());

  document.querySelector("h1")!.after(document.createElement("p"));
  expect(anchors.find(place)).toBe(document.querySelectorAll("p")[2]);

  document.body.append(second().cloneNode(true));
  document.body.append(document.querySelectorAll("p")[2]!.cloneNode(true));
  expect(anchors.find({ selector: "nav > p", quote: place.quote })).toBeNull();
  expect(
    anchors.find({ selector: "!!", quote: "not in the report" }),
  ).toBeNull();
});

test("a page that only holds scripts has nothing to pick", () => {
  document.body.innerHTML = "<script>draw()</script><canvas></canvas>";
  expect(previewAnchors(document).blocks()).toEqual([]);
});

function picker() {
  const sent: [string, object | undefined][] = [];
  const picking = previewPicker(document, {
    send: (type: string, fields?: object) => sent.push([type, fields]),
    trusted: () => true,
  });
  return { sent, picking };
}
const key = (name: string) =>
  window.dispatchEvent(
    new KeyboardEvent("keydown", { key: name, cancelable: true }),
  );
const picked = (sent: [string, object | undefined][]) =>
  sent.filter(([type]) => type === "anchor-picked").map(([, fields]) => fields);

test("arrows step through blocks and Enter picks one without reaching the report", () => {
  const { sent, picking } = picker();
  const authored = vi.fn();
  window.addEventListener("keydown", authored);
  picking.start();
  key("ArrowDown");
  key("ArrowDown");
  key("ArrowDown");
  key("ArrowUp");
  key("Enter");

  expect(picked(sent)).toMatchObject([{ quote: "Messages are sent once." }]);
  expect(authored).not.toHaveBeenCalled();
  key("ArrowDown");
  expect(authored).toHaveBeenCalledTimes(1);
  window.removeEventListener("keydown", authored);
});

test("a click picks the block under it instead of following it", () => {
  const { sent, picking } = picker();
  picking.start();
  const click = new MouseEvent("click", { bubbles: true, cancelable: true });
  document.querySelector("em")!.dispatchEvent(click);

  expect(click.defaultPrevented).toBe(true);
  expect(picked(sent)).toMatchObject([
    { quote: "Retry automatically after three failures." },
  ]);
});

test("text already selected is picked at once, and Escape leaves picking", () => {
  const { sent, picking } = picker();
  const range = document.createRange();
  range.selectNodeContents(document.querySelector("em")!);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  picking.start();
  expect(picked(sent)).toMatchObject([{ quote: "three" }]);

  window.getSelection()!.removeAllRanges();
  picking.start();
  key("Escape");
  expect(sent.at(-1)![0]).toBe("anchor-cancelled");
});

test("showing a place says whether it is still there and leaves the report unchanged", () => {
  const { picking } = picker();
  const place = previewAnchors(document).describe(second())!;
  const authored = second().outerHTML;
  expect(picking.show(place)).toBe(true);
  expect(second().outerHTML).toBe(authored);
  expect(picking.show({ selector: "nav", quote: "gone" })).toBe(false);
});
