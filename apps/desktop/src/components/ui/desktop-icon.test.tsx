// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import names from "@/assets/icons/icons.json";
import { DesktopIcon, type DesktopIconName } from "./desktop-icon";
import { IconButton } from "./icon-button";
import { TooltipProvider } from "./tooltip";

afterEach(cleanup);

it("gives an icon-only action one accessible name and supports keyboard activation", async () => {
  const openSearch = vi.fn();
  render(
    <TooltipProvider>
      <IconButton label="Search" onClick={openSearch}>
        <DesktopIcon name="Search" size={20} />
      </IconButton>
    </TooltipProvider>,
  );

  const search = screen.getByRole("button", { name: "Search" });
  expect(within(search).queryByRole("img")).toBeNull();
  expect(search.querySelector("svg")?.style.width).toBe("20px");
  const user = userEvent.setup();
  await user.tab();
  expect(document.activeElement).toBe(search);
  await user.keyboard("{Enter}");
  expect(openSearch).toHaveBeenCalledTimes(1);
});

it("renders all 508 registered names as 472 drawings at their original proportions", () => {
  const { container } = render(
    <>
      {(Object.keys(names) as DesktopIconName[]).map((name) => (
        <DesktopIcon key={name} name={name} label={name} />
      ))}
    </>,
  );

  const icons = [...container.querySelectorAll("svg")];
  expect(icons).toHaveLength(508);
  expect(icons.every((icon) => icon.children.length > 0)).toBe(true);
  expect(new Set(icons.map((icon) => icon.innerHTML)).size).toBe(472);

  const grid = screen.getByRole("img", { name: "Grid2x2" });
  for (const alias of ["Grid2X2", "LayoutGrid"]) {
    expect(screen.getByRole("img", { name: alias }).innerHTML).toBe(
      grid.innerHTML,
    );
  }
  expect(grid.getAttribute("viewBox")).toBe("0 0 24 24");
  expect(grid.getAttribute("stroke-width")).toBe("1.75");
  expect(grid.style.width).toBe("16px");
  const file = screen.getByRole("img", { name: "File" });
  expect(
    file.querySelector('path[d="M12.75 2.4V6.4A2.6 2.6 0 0 0 15.35 9H19.6"]'),
  ).toBeTruthy();
});
