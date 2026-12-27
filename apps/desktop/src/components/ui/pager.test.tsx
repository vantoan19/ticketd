// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { Pager } from "./pager";

test("keeps the paging action named and focused while loading", () => {
  const onMore = vi.fn();
  const { rerender } = render(<Pager onMore={onMore} />);
  const action = screen.getByRole("button", { name: "Show more" });
  action.focus();

  rerender(<Pager onMore={onMore} loading />);

  expect(screen.getByRole("button", { name: "Show more" })).toBe(action);
  expect(document.activeElement).toBe(action);
  expect(action.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(action);
  expect(onMore).not.toHaveBeenCalled();

  rerender(<Pager onMore={onMore} />);
  fireEvent.click(action);
  expect(onMore).toHaveBeenCalledOnce();
});
