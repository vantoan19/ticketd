// @vitest-environment jsdom
import { cleanup, screen } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { renderWithReads } from "@/test/render-with-reads";
import { SCRATCHPAD_BOARD_ID } from "./api";
import { Whiteboards } from "./Whiteboards";

afterEach(() => {
  cleanup();
  clearMocks();
});

it("shows Scratchpad's notes where they lie and marks the one asked for", async () => {
  mockIPC((command) =>
    command === "list_boards"
      ? [{ id: SCRATCHPAD_BOARD_ID, name: "Scratchpad", created_at: "" }]
      : command === "board_notes"
        ? [
            {
              id: "n1",
              board_id: SCRATCHPAD_BOARD_ID,
              body: "Ask Kozo Mill",
              x: 612,
              y: 64,
              width: 240,
              color: "teal",
              created_at: "",
            },
          ]
        : null,
  );
  renderWithReads(
    <TooltipProvider>
      <Whiteboards target={{ noteId: "n1", key: 1 }} />
    </TooltipProvider>,
  );

  const text = await screen.findByText("Ask Kozo Mill");
  const note = text.closest("article")!;
  expect(note.style.left).toBe("612px");
  expect(note.style.top).toBe("64px");
  expect(note.getAttribute("aria-current")).toBe("true");
  expect(screen.getByRole("heading", { name: "Scratchpad" })).toBeTruthy();
});
