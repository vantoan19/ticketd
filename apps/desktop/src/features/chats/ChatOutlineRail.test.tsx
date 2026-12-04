// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatOutlineRail } from "./ChatOutlineRail";

const agent = { id: "child", anchor: "delegation", label: "Review fixtures" };
const turns = [
  { id: "first", anchor: "prompt", label: "Check results", agents: [agent] },
  { id: "second", anchor: "latest", label: "Read logs", agents: [] },
];

afterEach(cleanup);

test("offers turn and delegation jumps when at least two turns fit", async () => {
  const onTurn = vi.fn();
  const onAgent = vi.fn();
  const outline = (narrow: boolean, hasTwo: boolean) => (
    <ChatOutlineRail
      turns={hasTwo ? turns : turns.slice(0, 1)}
      current="second"
      narrow={narrow}
      onTurn={onTurn}
      onAgent={onAgent}
    />
  );
  const { rerender } = render(outline(false, false));
  expect(screen.queryByRole("navigation", { name: "Turn Outline" })).toBeNull();
  rerender(outline(true, true));
  expect(screen.queryByRole("navigation", { name: "Turn Outline" })).toBeNull();
  rerender(outline(false, true));
  const trigger = screen.getByRole("button", { name: "Turn Outline, 2 turns" });
  fireEvent.pointerEnter(trigger, { pointerType: "mouse" });
  const current = await screen.findByRole("button", { name: "Read logs" });
  expect(current.getAttribute("aria-current")).toBe("location");
  fireEvent.click(current);
  expect(onTurn).toHaveBeenCalledWith(turns[1]);
  fireEvent.click(trigger);
  fireEvent.click(
    await screen.findByRole("button", { name: "Review fixtures" }),
  );
  expect(onAgent).toHaveBeenCalledWith(agent);
});
