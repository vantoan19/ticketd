// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { isMacPlatform } from "@/lib/platform";
import { DocumentFind } from "./DocumentFind";

afterEach(cleanup);

const findKeys = {
  key: "f",
  [isMacPlatform() ? "metaKey" : "ctrlKey"]: true,
};

function Reader() {
  const [main, setMain] = useState<HTMLElement | null>(null);
  return (
    <TooltipProvider>
      <DocumentFind scroller={main} onUnfold={vi.fn()} />
      <div ref={setMain}>
        <div className="markdown-document">
          <p>Payment rules</p>
          <p>Retry the payment once.</p>
        </div>
      </div>
    </TooltipProvider>
  );
}

it("stays on its match when the reader changes", async () => {
  render(<Reader />);
  fireEvent.keyDown(window, findKeys);
  const field = screen.getByRole("searchbox", { name: "Find in Document" });
  fireEvent.change(field, { target: { value: "payment" } });
  fireEvent.keyDown(field, { key: "Enter" });
  screen
    .getByText("Payment rules")
    .after(
      Object.assign(document.createElement("p"), { textContent: "Payment" }),
    );
  await waitFor(() =>
    expect(screen.getByRole("status").textContent).toBe("2 of 3"),
  );
});

it("in a Tabs panel, leaves a key pressed elsewhere alone", () => {
  render(
    <>
      <input aria-label="Elsewhere" />
      <div data-tabs-panel="">
        <Reader />
      </div>
    </>,
  );
  fireEvent.keyDown(
    screen.getByRole("textbox", { name: "Elsewhere" }),
    findKeys,
  );
  expect(screen.queryByRole("search")).toBeNull();
  fireEvent.keyDown(screen.getByText("Payment rules"), findKeys);
  expect(screen.getByRole("search")).toBeTruthy();
});

it("opens with Mod F, counts the matches, steps through them and closes", () => {
  render(<Reader />);
  fireEvent.keyDown(window, findKeys);
  const field = screen.getByRole("searchbox", { name: "Find in Document" });
  fireEvent.change(field, { target: { value: "payment" } });
  expect(screen.getByRole("status").textContent).toBe("1 of 2");
  fireEvent.keyDown(field, { key: "Enter" });
  expect(screen.getByRole("status").textContent).toBe("2 of 2");
  fireEvent.keyDown(field, { key: "Escape" });
  expect(screen.queryByRole("search")).toBeNull();
});
