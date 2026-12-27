// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

afterEach(cleanup);

function Menu({ indicators }: { indicators: boolean }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger>More</DropdownMenuTrigger>
      <DropdownMenuContent indicators={indicators}>
        <DropdownMenuItem>
          Open<DropdownMenuShortcut>↵</DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>Status</DropdownMenuSubTrigger>
          <DropdownMenuSubContent indicators={indicators}>
            <DropdownMenuItem>Todo</DropdownMenuItem>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

it("reserves the indicator column on every row, chevron or not, when asked", async () => {
  render(<Menu indicators />);
  fireEvent.keyDown(screen.getByText("More"), { key: "Enter" });
  const open = await screen.findByRole("menuitem", { name: /^Open/ });
  const status = screen.getByRole("menuitem", { name: "Status" });
  expect(open.className).toContain("pr-7.5");
  expect(status.className).toContain("pr-7.5");
  expect(status.querySelector("svg.absolute")).toBeTruthy();
});

it("leaves rows as they were without indicators", async () => {
  render(<Menu indicators={false} />);
  fireEvent.keyDown(screen.getByText("More"), { key: "Enter" });
  const open = await screen.findByRole("menuitem", { name: /^Open/ });
  expect(open.className).not.toContain("pr-7.5");
  expect(
    screen
      .getByRole("menuitem", { name: "Status" })
      .querySelector("svg.ml-auto"),
  ).toBeTruthy();
});
