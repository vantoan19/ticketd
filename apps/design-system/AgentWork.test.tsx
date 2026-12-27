import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, it, expect, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";
import * as stories from "./AgentWork.stories";
import * as layouts from "./Conversation.stories";

const { Start, Review, Interrupted, Failed } = composeStories(stories);
const { Stacked } = composeStories(layouts);
// PlanSteps shares a module with rich attachments. No Markdown or PDF viewer is used here.
vi.mock("@/features/chats/ChatMarkdown", () => ({}));
afterEach(cleanup);

it(
  "starts a sample task by keyboard, reads the tool result, answers and approves only after review",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Start />
      </TooltipProvider>,
    );
    const field = screen.getByRole("textbox", { name: "Message" });
    await user.clear(field);
    expect(
      screen
        .getByRole("button", { name: "Start Chat" })
        .hasAttribute("disabled"),
    ).toBe(true);
    await user.type(field, "Review the report{Enter}");
    await user.click(screen.getByRole("button", { name: "Read report" }));
    expect(
      screen.getByRole("region", { name: /Output of/ }).textContent,
    ).toContain("2 of 3 checks");
    await user.click(screen.getByRole("button", { name: "Continue" }));
    expect(
      screen.queryByRole("button", { name: "Approve changes" }),
    ).toBeNull();
    await user.click(screen.getByRole("button", { name: "Include the count" }));
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText(/Version 1 proposed by the agent/)).toBeDefined();
    expect(dialog.getByText(/3 of 3 checks passed/)).toBeDefined();
    await user.click(dialog.getByRole("button", { name: "Approve changes" }));
    expect(await screen.findByText("Changes approved")).toBeDefined();
    expect(screen.getByText("Review the report")).toBeDefined();
  },
);

it(
  "retains review comments after dismissal, sends back changes and allows revision",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Review />
      </TooltipProvider>,
    );
    const open = screen.getByRole("button", { name: "Review changes" });
    await user.click(open);
    const note = screen.getByRole("textbox", { name: "Review comment" });
    await user.type(note, "Include the date{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(open));
    await user.click(open);
    expect(screen.getByDisplayValue("Include the date")).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Send back" }));
    expect(await screen.findByText("Include the date")).toBeDefined();
    expect(screen.queryByText("Changes approved")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Resume work" }));
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    expect(
      within(screen.getByRole("dialog")).getByText(
        /Version 2 proposed by the agent/,
      ),
    ).toBeDefined();
    expect(within(screen.getByRole("dialog")).getByText(/May 8/)).toBeDefined();
  },
);

it(
  "resumes from the last completed step after interruption",
  { timeout: 30000 },
  async () => {
    render(
      <TooltipProvider>
        <Interrupted />
      </TooltipProvider>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Resume work" }));
    expect(
      screen.getByRole("button", { name: "Include the count" }),
    ).toBeDefined();
    expect(screen.getAllByRole("button", { name: "Read report" })).toHaveLength(
      1,
    );
  },
);

it(
  "shows a failed check before retry and exposes the successful evidence",
  { timeout: 30000 },
  async () => {
    render(
      <TooltipProvider>
        <Failed />
      </TooltipProvider>,
    );
    expect(screen.getByRole("alert").textContent).toContain("Couldn't verify");
    expect(screen.queryByRole("button", { name: "Review changes" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    await userEvent.click(
      screen.getByRole("button", { name: "View evidence" }),
    );
    expect(
      screen.getByRole("region", { name: /Output of/ }).textContent,
    ).toContain("3 passed");
  },
);

it(
  "preserves the draft on stacked navigation and returns focus to the selected chat",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <Stacked />
      </TooltipProvider>,
    );
    const input = screen.getByRole("textbox", { name: "Message" });
    await user.clear(input);
    await user.type(input, "Keep this draft");
    await user.click(screen.getByRole("button", { name: "Back to Chats" }));
    const chat = screen.getByRole("button", { name: "Report checks" });
    await waitFor(() => expect(document.activeElement).toBe(chat));
    await user.keyboard("{Enter}");
    expect(screen.getByDisplayValue("Keep this draft")).toBeDefined();
  },
);
