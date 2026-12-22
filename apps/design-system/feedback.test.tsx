import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen, within } from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as failures from "@/components/ui/failure-alert.stories";
import * as empty from "@/components/ui/empty-state.stories";
import * as graphs from "@/components/ui/graph-kit.stories";
import * as lines from "@/components/ui/status-line.stories";
import * as motion from "@/components/ui/motion.stories";
import * as paths from "@/components/ui/path-text.stories";
import * as progress from "@/components/ui/progress.stories";
import * as history from "@/components/ui/timeline.stories";

afterEach(cleanup);

it("replaces the report skeleton with a loaded row", async () => {
  const { Loading } = composeStories(progress);
  render(<Loading />);
  expect(screen.getByRole("status").textContent).toContain("Loading reports");
  await userEvent.click(screen.getByRole("button", { name: "Finish loading" }));
  expect(screen.getByRole("status").textContent).toContain(
    "Weekly release notes",
  );
});

it("keeps diagnostics behind Details and recovers the region after a retry", async () => {
  const { LoadFailure } = composeStories(failures);
  render(<LoadFailure />);
  expect(screen.queryByText(/read_timeout/)).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: /Details/ }));
  expect(screen.getByText(/read_timeout/)).toBeDefined();
  await userEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("status").textContent).toContain("Report loaded");
});

it("removes a filter to recover results without reloading", async () => {
  const { NoMatches } = composeStories(empty);
  render(<NoMatches />);
  expect(
    screen.getByText("No results in Release notes with 1 filter applied."),
  ).toBeDefined();
  await userEvent.click(
    screen.getByRole("button", { name: "Remove Status is Blocked" }),
  );
  expect(screen.getByRole("status").textContent).toContain("Weekly review");
});

it("keeps the full filename and highlights literal matches", () => {
  const { LongPath } = composeStories(paths);
  render(
    <TooltipProvider>
      <LongPath />
    </TooltipProvider>,
  );
  expect(screen.getByText("weekly-review.md")).toBeDefined();
  expect(screen.getByText(".md", { selector: "mark" })).toBeDefined();
});

it("names the progress bar and pairs its value with words", () => {
  const { Completion } = composeStories(progress);
  render(<Completion value={3} />);
  expect(
    screen
      .getByRole("progressbar", { name: "Reports reviewed" })
      .getAttribute("aria-valuenow"),
  ).toBe("3");
  expect(screen.getByText("3 of 4 reviewed")).toBeDefined();
});

it("undoes a removal through the pane status line", async () => {
  const { Undo } = composeStories(lines);
  render(
    <MotionProvider>
      <TooltipProvider>
        <Undo />
      </TooltipProvider>
    </MotionProvider>,
  );
  await userEvent.click(screen.getByRole("button", { name: "Remove report" }));
  expect(screen.getByText("No reports left")).toBeDefined();
  await userEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect(screen.getByRole("button", { name: "Remove report" })).toBeDefined();
});

it("keeps authored updates visible while revealing changes by keyboard", async () => {
  const { Activity } = composeStories(history);
  render(
    <MotionProvider>
      <TooltipProvider>
        <Activity />
      </TooltipProvider>
    </MotionProvider>,
  );
  const toggle = screen.getByRole("button", { name: "2 changes" });
  toggle.focus();
  await userEvent.keyboard("{Enter}");
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("Added a reviewer")).toBeDefined();
  expect(screen.getByRole("article")).toBeDefined();
});

it("retains the full title on selection and bounds zoom", async () => {
  const { Selection } = composeStories(graphs);
  render(
    <MotionProvider>
      <TooltipProvider>
        <Selection />
      </TooltipProvider>
    </MotionProvider>,
  );
  const region = within(
    screen.getByRole("region", { name: "Report dependencies" }),
  );
  const card = region.getByRole("button", {
    name: /^T-DE2 Blocked Publish the weekly/,
  });
  expect(card.textContent?.replace(/\s+/g, " ")).toBe(
    card.getAttribute("aria-label"),
  );
  await userEvent.click(card);
  expect(
    screen.getByRole("heading", { name: /Publish the weekly report/ }),
  ).toBeDefined();
  const plus = region.getByRole("button", { name: "Zoom in" });
  plus.focus();
  await userEvent.keyboard("{Enter}");
  expect(plus.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(plus);
  await userEvent.keyboard("{Enter}");
  expect(
    region.getByRole("button", { name: "Zoom 120%, zoom to 100%" }),
  ).toBeDefined();
});

it("changes the words immediately under zero-duration motion", async () => {
  const { Disclosure } = composeStories(motion);
  const root = document.documentElement.style;
  const duration = root.getPropertyValue("--dur-enter");
  root.setProperty("--dur-enter", "0ms");
  try {
    render(
      <MotionProvider>
        <Disclosure />
      </MotionProvider>,
    );
    const toggle = screen.getByRole("button", { name: "Show details" });
    await userEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(toggle.textContent).toBe("Hide details");
    await userEvent.click(toggle);
    expect(toggle.textContent).toBe("Show details");
  } finally {
    root.setProperty("--dur-enter", duration);
  }
});
