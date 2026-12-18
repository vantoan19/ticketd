// @vitest-environment jsdom
import { render } from "@testing-library/react";
import { expect, it } from "vitest";
import { MotionProvider, Presence } from "@/components/ui/motion";
import { frames } from "@/test/motion-clock";
import { motionTestbed, SETTLED_MS } from "@/test/motion-testbed";
import { TicketRowsSkeleton } from "./TicketRowsSkeleton";

// Placeholders are mounted by the shared waiting gate after 300 ms, then fade
// up from a soft blur, a short step apart (DESIGN.md section 12).

const STAGGER_MS = 24;
const testbed = motionTestbed();

const rows = () => [
  ...document.querySelectorAll<HTMLElement>("ul.ticket-rows > li"),
];

function renderRows() {
  render(
    <MotionProvider>
      <TicketRowsSkeleton count={3} />
    </MotionProvider>,
  );
}

it("rows start soft and below their place", () => {
  renderRows();
  const [first] = rows();
  expect(first?.style.opacity).toBe("0");
  expect(first?.style.transform).toContain("translateY(6px)");
  expect(first?.style.filter).toBe("blur(4px)");
});

it("the rows fade up one after another as soon as mounted", async () => {
  renderRows();
  await frames();
  // The first row starts right away; the last waits two more stagger steps.
  await testbed.advance(STAGGER_MS);
  const [first, , last] = rows();
  expect(Number(first?.style.opacity)).toBeGreaterThan(0);
  expect(last?.style.opacity).toBe("0");
  await testbed.advance(SETTLED_MS);
  expect(rows().map((row) => row.style.opacity)).toEqual(["1", "1", "1"]);
});

it("rows are in place at once under reduced motion", async () => {
  testbed.reduceMotion();
  renderRows();
  await frames();
  expect(rows().map((row) => row.style.opacity)).toEqual(["1", "1", "1"]);
});

it("placeholders are not page rows: none is marked for a page arrival", () => {
  renderRows();
  expect(rows().some((row) => row.hasAttribute("data-arrive"))).toBe(false);
});

it("fades up even where the pane's own Presence skips initial animations", async () => {
  // The pane mounts its list in a Presence with `initial={false}`, which would
  // otherwise show the first render's rows at once.
  render(
    <MotionProvider>
      <Presence initial={false}>
        <div key="list">
          <TicketRowsSkeleton count={3} />
        </div>
      </Presence>
    </MotionProvider>,
  );
  expect(rows().map((row) => row.style.opacity)).toEqual(["0", "0", "0"]);
  await frames();
  await testbed.advance(STAGGER_MS);
  expect(Number(rows()[0]?.style.opacity)).toBeGreaterThan(0);
  await testbed.advance(SETTLED_MS);
  expect(rows().map((row) => row.style.opacity)).toEqual(["1", "1", "1"]);
});

it("continuous cold-start skeletons render immediately without fade-from-zero or blur styles", () => {
  render(
    <MotionProvider>
      <TicketRowsSkeleton count={7} continuous />
    </MotionProvider>,
  );
  const rendered = rows();
  expect(rendered).toHaveLength(7);
  for (const row of rendered) {
    expect(row.style.opacity).toBe("");
    expect(row.style.transform).toBe("");
    expect(row.style.filter).toBe("");
    expect(row.hasAttribute("data-arrive")).toBe(false);
  }
  const skeletons = document.querySelectorAll('[data-slot="skeleton"]');
  expect(skeletons.length).toBeGreaterThan(0);
  for (const skeleton of skeletons) {
    expect(skeleton.hasAttribute("data-immediate")).toBe(true);
  }
});
