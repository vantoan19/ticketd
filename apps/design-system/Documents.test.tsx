import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as stories from "./Documents.stories";

afterEach(cleanup);
const { ReleaseGuide } = composeStories(stories);

it("keeps the Document draft through both pane changes and returns to the updated list", async () => {
  render(
    <TooltipProvider>
      <ReleaseGuide />
    </TooltipProvider>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /^Release guide/ }),
  );
  expect(
    await screen.findByText("Record the final decision in the handoff."),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const title = await screen.findByRole("textbox", { name: "Title" });
  fireEvent.change(title, { target: { value: "Updated release guide" } });
  fireEvent.click(screen.getByRole("button", { name: "Read full width" }));
  expect(screen.getByDisplayValue("Updated release guide")).toBe(title);
  fireEvent.click(
    screen.getByRole("button", { name: "Show the Documents list" }),
  );
  expect(screen.getByDisplayValue("Updated release guide")).toBe(title);
  fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
  await waitFor(() =>
    expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull(),
  );
  fireEvent.click(screen.getByRole("button", { name: "Back to Documents" }));
  expect(
    await screen.findByRole("button", { name: /^Updated release guide/ }),
  ).toBeTruthy();
}, 30000);
