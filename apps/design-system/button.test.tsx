import { composeStories } from "@storybook/react-vite";
import { render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import * as stories from "@/components/ui/button.stories";

const { Busy } = composeStories(stories);

it("keeps the action focusable while saving and blocks duplicate clicks", () => {
  const onClick = vi.fn();
  render(<Busy onClick={onClick} />);
  const button = screen.getByRole("button", { name: "Save changes" });
  button.focus();
  button.click();
  expect(button.getAttribute("aria-busy")).toBe("true");
  expect(button.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(button);
  expect(onClick).not.toHaveBeenCalled();
});
