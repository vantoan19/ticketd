import { composeStories } from "@storybook/react-vite";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { userEvent } from "storybook/test";
import { afterEach, expect, it, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";
import * as stories from "./ChatNavigation.stories";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const { Navigation, Narrow } = composeStories(stories);

it.each([
  { Story: Navigation, layout: "side by side", width: 1280 },
  { Story: Narrow, layout: "stacked", width: 390 },
])(
  "opens Steps without a file-drop warning in the $layout story",
  { timeout: 30000 },
  async ({ Story, layout, width }) => {
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(
      width,
    );
    const user = userEvent.setup();
    const { unmount } = render(
      <MotionProvider>
        <TooltipProvider>
          <Story />
        </TooltipProvider>
      </MotionProvider>,
    );

    const row = await screen.findByRole("button", {
      name: /^Rate-limit failed logins/,
    });
    await user.click(row);
    expect(screen.queryByText(/Couldn.t turn on file drop/)).toBeNull();
    const earlier = await screen.findByRole("button", {
      name: /^Changed T-12, read 3 files and edited 1 file/,
      expanded: false,
    });
    earlier.focus();
    await user.keyboard("{Enter}");
    expect(earlier.getAttribute("aria-expanded")).toBe("true");
    expect(document.activeElement).toBe(earlier);

    const failed = screen.getByRole("button", {
      name: /^Run npm run test:all.*Failed/i,
    });
    failed.focus();
    await user.keyboard("{Enter}");
    const output = screen.getByRole("region", {
      name: "Output of npm run test:all",
    });
    output.focus();
    expect(document.activeElement).toBe(output);
    expect(screen.queryByText(/Couldn.t turn on file drop/)).toBeNull();

    // Close the Steps so their remembered disclosure state stays at the default.
    failed.focus();
    await user.keyboard("{Enter}");
    earlier.focus();
    await user.keyboard("{Enter}");

    if (layout === "stacked") {
      await user.click(screen.getByRole("button", { name: "Back to Chats" }));
      expect(document.activeElement).toBe(row);
    }
    await user.click(
      screen.getByRole("button", { name: /^Alert on-call when logins spike/ }),
    );
    await screen.findByText(
      "Page the on-call engineer when failed logins spike.",
    );
    expect(screen.queryByText(/Couldn.t turn on file drop/)).toBeNull();

    unmount();
    await waitFor(async () => {
      await expect(invoke("attachment_upload_limit")).rejects.toThrow();
    });
  },
);
