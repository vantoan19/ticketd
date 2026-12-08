// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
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

test("uses soft DESIGN.md §8 resting tick tokens and keeps gutter clear of stream content", () => {
  render(
    <ChatOutlineRail
      turns={turns}
      current="second"
      narrow={false}
      onTurn={vi.fn()}
      onAgent={vi.fn()}
    />,
  );

  const nav = screen.getByRole("navigation", { name: "Turn Outline" });
  expect(nav.className).toContain("chat-outline-rail");
  const trigger = screen.getByRole("button", { name: "Turn Outline, 2 turns" });
  expect(trigger.className).toContain("chat-outline-trigger");

  const tickNodes = [
    ...nav.querySelectorAll<HTMLElement>(".chat-outline-tick"),
  ];
  expect(tickNodes).toHaveLength(3);
  expect(tickNodes.some((el) => el.className.includes("bg-foreground"))).toBe(
    false,
  );
  expect(
    tickNodes.filter((el) => el.hasAttribute("data-current")),
  ).toHaveLength(1);
  expect(tickNodes.filter((el) => el.hasAttribute("data-sub"))).toHaveLength(1);

  const toolsCss = readFileSync(
    join(__dirname, "chat-transcript-tools.css"),
    "utf8",
  );
  expect(toolsCss).toContain(
    '@import "../../components/ui/surface-roles/chats-transcript-tools.css"',
  );

  const toolsRoleCss = readFileSync(
    join(
      __dirname,
      "../../components/ui/surface-roles/chats-transcript-tools.css",
    ),
    "utf8",
  );
  expect(toolsRoleCss).toContain("background: var(--track)");
  expect(toolsRoleCss).toContain("background: var(--control-boundary)");
  expect(toolsRoleCss).toContain("background: var(--foreground)");

  const chatsCss = readFileSync(join(__dirname, "chats.css"), "utf8");
  expect(chatsCss).toMatch(
    /\.chat-reading:has\(\.chat-outline-rail\)\s*\.chat-scroll\s*\{[^}]*padding-right:\s*calc\(var\(--chat-gutter\)\s*\+\s*28px\)/,
  );
});
