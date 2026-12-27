// @vitest-environment jsdom
import { Profiler, memo, useState } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { createComponentDrawCounter } from "./component-draws";

afterEach(cleanup);

test("counts every rendered component in an unmemoized subtree rather than commits", () => {
  function Leaf({ label }: { label: string }) {
    return <span>{label}</span>;
  }
  function Parent() {
    const [tick, setTick] = useState(0);
    return (
      <div>
        <button type="button" onClick={() => setTick((t) => t + 1)}>
          tick-{tick}
        </button>
        <Leaf label={`a-${tick}`} />
        <Leaf label={`b-${tick}`} />
        <Leaf label={`c-${tick}`} />
      </div>
    );
  }
  const counter = createComponentDrawCounter();
  const { container } = render(
    <Profiler id="tree" onRender={counter.onRender}>
      <Parent />
    </Profiler>,
  );
  counter.attach(container);
  counter.reset();

  fireEvent.click(screen.getByRole("button", { name: "tick-0" }));
  expect(counter.draws("tree")).toBe(4);
});

test("counts only the changed rows in a memoized list", () => {
  const Row = memo(function Row({ active }: { active: boolean }) {
    return <li data-active={active || undefined}>{active ? "on" : "off"}</li>;
  });
  function List() {
    const [selected, setSelected] = useState(0);
    return (
      <div>
        <button
          type="button"
          onClick={() => setSelected((i) => (i === 0 ? 1 : 0))}
        >
          swap
        </button>
        <ul>
          {Array.from({ length: 10 }, (_, index) => (
            <Row key={index} active={index === selected} />
          ))}
        </ul>
      </div>
    );
  }
  const counter = createComponentDrawCounter();
  const { container } = render(
    <Profiler id="list" onRender={counter.onRender}>
      <List />
    </Profiler>,
  );
  counter.attach(container);
  counter.reset();

  // First swap (A -> B): List + row 0 + row 1 = 3.
  fireEvent.click(screen.getByRole("button", { name: "swap" }));
  expect(counter.draws("list")).toBe(3);

  // Second swap (B -> A, exercising React fiber double-buffering): still +3 = 6.
  fireEvent.click(screen.getByRole("button", { name: "swap" }));
  expect(counter.draws("list")).toBe(6);

  // Reset then swap once more: exactly 3 again.
  counter.reset();
  fireEvent.click(screen.getByRole("button", { name: "swap" }));
  expect(counter.draws("list")).toBe(3);
});
