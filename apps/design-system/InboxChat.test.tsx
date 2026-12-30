import * as chats from "./Chats.stories";
import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  render,
  screen,
  within,
  waitFor,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { MotionProvider } from "@/components/ui/motion";
import * as inbox from "./Inbox.stories";

afterEach(cleanup);

it(
  "opens the chosen Inbox question and returns to the same row without answering",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { NeedsYou } = composeStories(inbox);
    render(
      <MotionProvider>
        <TooltipProvider>
          <NeedsYou />
        </TooltipProvider>
      </MotionProvider>,
    );
    const row = screen.getByRole("button", { name: /^Review keyboard checks/ });
    expect(row.textContent).toContain("Question");
    row.focus();
    await user.keyboard("{Enter}");
    expect(
      screen.getByRole("group", { name: "Which layout should I check first?" }),
    ).toBeDefined();
    const back = screen.getByRole("button", { name: "Back to Inbox" });
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(back);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(row));
    expect(row.textContent).toContain("Question");
  },
);
it(
  "answers the focused Chat and leaves only the unanswered request in Inbox",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { WaitingForInput } = composeStories(chats);
    render(
      <MotionProvider>
        <TooltipProvider>
          <WaitingForInput />
        </TooltipProvider>
      </MotionProvider>,
    );
    const group = screen.getByRole("group", {
      name: "Who should the notes address?",
    });
    const option = within(group).getByRole("button", { name: /Customers/ });
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(option);
    await user.keyboard("{Enter}");
    expect(screen.getByText("You chose Customers.")).toBeDefined();
    expect(await screen.findByText("Working")).toBeDefined();
    const back = screen.getByRole("button", { name: "Back to Inbox" });
    expect(document.activeElement).toBe(back);
    await user.keyboard("{Enter}");
    expect(
      screen.queryByRole("button", { name: /^Draft release notes/ }),
    ).toBeNull();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: /^Review keyboard checks/ }),
    );
  },
);

it(
  "shows wider grants behind the arrow and preserves the retry choice",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { WaitingForInput } = composeStories(chats);
    render(
      <MotionProvider>
        <TooltipProvider>
          <WaitingForInput example="split approval" answerMode="fail once" />
        </TooltipProvider>
      </MotionProvider>,
    );
    const scope = screen.getByRole("group", {
      name: /Codex requests approval/,
    });
    expect(within(scope).queryByText("Allow for this session")).toBeNull();
    await user.keyboard("2");
    expect(await screen.findByText("Pick again to retry.")).toBeDefined();

    within(scope).getByRole("button", { name: "More ways to allow" }).focus();
    await user.keyboard("{Enter}");
    await user.click(
      screen.getByRole("menuitem", { name: "Allow for this session" }),
    );
    expect(
      await screen.findByText("You chose Allow for this session."),
    ).toBeDefined();
  },
);

it(
  "keeps edited answers between questions and through a failed submission",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    const { WaitingForInput } = composeStories(chats);
    render(
      <MotionProvider>
        <TooltipProvider>
          <WaitingForInput
            example="multiple questions"
            answerMode="fail once"
          />
        </TooltipProvider>
      </MotionProvider>,
    );
    await user.keyboard("1{Enter}");
    expect(
      screen.getByRole("heading", {
        name: "Which changes should the notes cover?",
      }),
    ).toBeDefined();
    expect(screen.getByText("Choose any that apply.")).toBeDefined();
    await user.keyboard("1{ArrowDown} ");
    const field = screen.getByRole("textbox", { name: "Something else" });
    await user.type(field, "Version 2");
    expect(screen.getByText("3 chosen")).toBeDefined();

    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(
      screen.getByRole("button", { name: "Customers", pressed: true }),
    ).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Next question" }));
    expect(
      screen.getByRole("textbox", { name: "Something else" }),
    ).toHaveProperty("value", "Version 2");

    await user.click(screen.getByRole("button", { name: "Send answers" }));
    expect(await screen.findByText(/Couldn.t send your answer/)).toBeDefined();
    expect(
      screen.getByRole("button", { name: "Keyboard shortcuts", pressed: true }),
    ).toBeDefined();
    expect(
      screen.getByRole("textbox", { name: "Something else" }),
    ).toHaveProperty("value", "Version 2");
    await user.click(screen.getByRole("button", { name: "Send answers" }));
    expect(
      await screen.findByText(
        "You chose Customers, Keyboard shortcuts, Search, Version 2.",
      ),
    ).toBeDefined();
  },
);
