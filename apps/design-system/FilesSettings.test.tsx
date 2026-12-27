import { composeStories } from "@storybook/react-vite";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { userEvent } from "storybook/test";
import { afterEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as files from "./Files.stories";
import * as settings from "./Settings.stories";

// The library also supports PDF. These text-only fixtures never start a worker.
vi.mock("@/features/attachments/pdf-document", () => ({}));
const { LongFilename, PreviewFailure } = composeStories(files);
const { CreateGroup, SaveFailure } = composeStories(settings);

afterEach(cleanup);

it(
  "keeps a long filename accessible and opens its text with Enter",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <LongFilename />
      </TooltipProvider>,
    );
    const file = await screen.findByRole("button", {
      name: /^weekly-report-.*-approved\.txt/,
    });
    file.focus();
    await user.keyboard("{Enter}");
    const text = await screen.findByRole("document", {
      name: /Text of weekly-report/,
    });
    expect(text.textContent).toContain("All three checks passed");
  },
);

it(
  "retries a failed text preview without selecting the file again",
  { timeout: 30000 },
  async () => {
    render(
      <TooltipProvider>
        <PreviewFailure />
      </TooltipProvider>,
    );
    await userEvent.click(
      await screen.findByRole("button", { name: /^weekly-report-/ }),
    );
    await userEvent.click(await screen.findByRole("button", { name: "Retry" }));
    expect(
      (await screen.findByRole("document", { name: /Text of weekly-report/ }))
        .textContent,
    ).toContain("All three checks passed");
  },
);

it(
  "validates a reserved name and shows the saved group in Settings",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <CreateGroup />
      </TooltipProvider>,
    );
    await user.click(await screen.findByRole("button", { name: "New group" }));
    const modal = within(
      await screen.findByRole("dialog", { name: "New group" }),
    );
    const input = modal.getByLabelText("Name");
    const create = modal.getByRole("button", { name: "Create group" });
    await user.type(input, "Status");
    expect(create.hasAttribute("disabled")).toBe(true);
    await user.clear(input);
    await user.type(input, "Category");
    await waitFor(() => expect(create.hasAttribute("disabled")).toBe(false));
    await user.click(create);
    expect(
      await screen.findByRole("button", { name: "Category actions" }),
    ).toBeDefined();
  },
);

it(
  "keeps the failed name editable until a corrected save succeeds",
  { timeout: 30000 },
  async () => {
    const user = userEvent.setup();
    render(
      <TooltipProvider>
        <SaveFailure />
      </TooltipProvider>,
    );
    await user.click(await screen.findByRole("button", { name: "New group" }));
    const modal = within(
      await screen.findByRole("dialog", { name: "New group" }),
    );
    const input = modal.getByLabelText("Name");
    const create = modal.getByRole("button", { name: "Create group" });
    await user.type(input, "Type");
    await waitFor(() => expect(create.hasAttribute("disabled")).toBe(false));
    await user.click(create);
    expect(await modal.findByRole("alert")).toBeDefined();
    expect(modal.getByDisplayValue("Type")).toBe(input);
    await user.clear(input);
    await user.type(input, "Area");
    await waitFor(() => expect(create.hasAttribute("disabled")).toBe(false));
    await user.click(create);
    expect(
      await screen.findByRole("button", { name: "Area actions" }),
    ).toBeDefined();
  },
);
