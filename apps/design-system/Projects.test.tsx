import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as stories from "./Projects.stories";

afterEach(cleanup);

it("inspects checkouts and switches to an archived project with read-only instructions", async () => {
  const { Checkouts } = composeStories(stories);
  render(
    <TooltipProvider>
      <Checkouts />
    </TooltipProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: /^Desktop/ }));
  const paths = within(
    screen.getByRole("list", { name: "Checkouts of Desktop" }),
  ).getAllByRole("listitem");
  expect(paths).toHaveLength(2);
  const primary = paths.find((path) =>
    path.textContent?.includes("First checkout"),
  );
  expect(primary?.textContent).toContain("/workspace/desktop");
  fireEvent.click(screen.getByRole("radio", { name: "Archived" }));
  expect(screen.queryByRole("button", { name: /^Desktop/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Prototype/ }));
  expect(await screen.findByText("Record the migration owner.")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Reactivate Prototype" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Change Workflow guide" }),
  ).toBeNull();
}, 30000);
