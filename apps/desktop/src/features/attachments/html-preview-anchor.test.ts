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
type Step = { selector: string; value?: string; checked?: boolean };
type Picker = {
  restore: (place: {
    selector: string;
    quote: string;
    steps: Step[];
  }) => Promise<{ found: boolean; restored: boolean }>;
  forget: () => void;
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

test("the words of parts on their own lines are read apart", () => {
  document.body.innerHTML = `<div>Expires<span style="display:block">08 / 28</span></div>`;
  const place = previewAnchors(document).describe(
    document.querySelector("div")!,
  )!;
  expect(place.quote).toBe("Expires 08 / 28");
});

test("a place kept when separate lines were read together is still found", () => {
  document.body.innerHTML = `<table><tr><td>A4</td><td>matte</td></tr></table>`;
  const row = document.querySelector("tr")!;
  expect(
    previewAnchors(document).find({ selector: "nav", quote: "A4matte" }),
  ).toBe(row);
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

const GUIDE = `
  <button>A4</button><button>50 x 70 cm</button>
  <a href="other.html" role="button">Other page</a>
  <form><button>Send</button></form>
  <input id="name"><input id="secret" type="password"><input id="file" type="file">
  <input id="card" autocomplete="cc-number"><input id="code" autocomplete="one-time-code">
  <input id="frame" type="checkbox">
  <p id="size">21 x 29.7 cm</p>`;

function guide() {
  document.body.innerHTML = GUIDE;
  document.querySelectorAll("button")[1]!.addEventListener("click", () => {
    document.querySelector("#size")!.textContent = "50 x 70 cm frame";
  });
  document
    .querySelector("form")!
    .addEventListener("submit", (event) => event.preventDefault());
}
const type = (id: string, value: string) => {
  const field = document.querySelector<HTMLInputElement>(id)!;
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
};
const pickedSteps = (sent: [string, object | undefined][]) =>
  (picked(sent).at(-1) as { steps?: Step[] }).steps;
function pickSize(picking: Picker) {
  picking.start();
  document
    .querySelector("#size")!
    .dispatchEvent(
      new MouseEvent("click", { bubbles: true, cancelable: true }),
    );
}

test("a place keeps what was done, and nothing that leaves the page or is secret", () => {
  guide();
  const { sent, picking } = picker();
  picking.forget();
  document.querySelectorAll("button")[1]!.click();
  document.querySelector<HTMLElement>("a")!.click();
  document.querySelectorAll("button")[2]!.click();
  type("#name", "A");
  type("#name", "Ada");
  type("#secret", "hunter2");
  type("#card", "4242424242424242");
  type("#code", "123456");
  document.querySelector<HTMLInputElement>("#frame")!.click();
  pickSize(picking);

  expect(pickedSteps(sent)).toEqual([
    { selector: "body > button:nth-of-type(2)" },
    { selector: "#name", value: "Ada" },
    { selector: "#frame", checked: true },
  ]);
});

test("the steps are repeated before the words are compared, and are kept once", async () => {
  guide();
  const { sent, picking } = picker();
  const steps = [{ selector: "body > button:nth-of-type(2)" }];
  await expect(
    picking.restore({ selector: "#size", quote: "50 x 70 cm frame", steps }),
  ).resolves.toEqual({ found: true, restored: true });
  pickSize(picking);
  expect(pickedSteps(sent)).toEqual(steps);
});

test("a missing control leaves the page shown without its earlier state", async () => {
  guide();
  const { picking } = picker();
  await expect(
    picking.restore({
      selector: "#size",
      quote: "50 x 70 cm frame",
      steps: [{ selector: "#gone" }],
    }),
  ).resolves.toEqual({ found: false, restored: false });
});

test("a step that would submit a form is not taken", async () => {
  guide();
  const { picking } = picker();
  const submitted = vi.fn();
  document.querySelector("form")!.addEventListener("submit", submitted);
  const result = await picking.restore({
    selector: "#size",
    quote: "21 x 29.7 cm",
    steps: [{ selector: "body > form:nth-of-type(1) > button:nth-of-type(1)" }],
  });
  expect(result.restored).toBe(false);
  expect(submitted).not.toHaveBeenCalled();
});

test("a card is a thing of its own, named by its title", () => {
  document.body.innerHTML = `
    <div id="card" style="border: 1px solid">
      <strong>Fern print</strong><p>A4, matte.</p>
    </div>
    <div><p>Not drawn as a box.</p><p>So only its lines are things.</p></div>`;
  for (const element of document.body.querySelectorAll("*"))
    element.getBoundingClientRect = () =>
      ({
        left: 0,
        top: 0,
        right: 200,
        bottom: 90,
        width: 200,
        height: 90,
      }) as DOMRect;
  const picker = previewPicker(document, {
    send: () => {},
    trusted: () => true,
  }) as unknown as { targets: () => { name?: string; box: boolean }[] };
  expect(
    picker
      .targets()
      .filter((each) => each.box)
      .map((each) => each.name),
  ).toEqual(["Fern print card"]);
});
