// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { DocumentFind } from "./DocumentFind";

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

it("opens with Mod F, counts the matches, steps through them and closes", () => {
  render(<Reader />);
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  const field = screen.getByRole("searchbox", { name: "Find in Document" });
  fireEvent.change(field, { target: { value: "payment" } });
  expect(screen.getByRole("status").textContent).toBe("1 of 2");
  fireEvent.keyDown(field, { key: "Enter" });
  expect(screen.getByRole("status").textContent).toBe("2 of 2");
  fireEvent.keyDown(field, { key: "Escape" });
  expect(screen.queryByRole("search")).toBeNull();
});
