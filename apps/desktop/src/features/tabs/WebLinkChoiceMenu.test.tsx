// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { WebLinkChoiceMenu } from "./WebLinkChoiceMenu";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

describe("WebLinkChoiceMenu", () => {
  afterEach(() => {
    cleanup();
    document.body.innerHTML = "";
  });

  it("renders with ui-menu styling, rounded-md rows, arrow navigation, and Tab dismissal", () => {
    const anchor = document.createElement("a");
    document.body.appendChild(anchor);
    const onOpenChange = vi.fn();
    const onChoose = vi.fn();

    render(
      <WebLinkChoiceMenu
        open
        url="https://vite.dev/guide"
        host="vite.dev"
        anchor={anchor}
        onOpenChange={onOpenChange}
        onChoose={onChoose}
      />,
    );

    const menu = screen.getByRole("menu", { name: "Open vite.dev" });
    const popoverContent = menu.closest('[data-slot="popover-content"]');
    expect(popoverContent?.classList.contains("ui-popover")).toBe(true);
    expect(popoverContent?.firstElementChild).toBe(menu);
    expect(menu.className).toContain("p-1.25");

    const inApp = within(menu).getByRole("menuitem", {
      name: "Open in ticketd",
    });
    const external = within(menu).getByRole("menuitem", {
      name: "Open in your browser",
    });
    const always = within(menu).getByRole("menuitemcheckbox", {
      name: "Always do this",
    });
    expect(inApp.className).toContain("rounded-md");
    expect(inApp.className).not.toContain("rounded-sm");

    inApp.focus();
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(document.activeElement).toBe(external);

    fireEvent.keyDown(menu, { key: "End" });
    expect(document.activeElement).toBe(always);

    fireEvent.keyDown(menu, { key: "Home" });
    expect(document.activeElement).toBe(inApp);

    fireEvent.keyDown(menu, { key: "Tab" });
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("toggles Always do this and passes remember flag to onChoose", () => {
    const anchor = document.createElement("a");
    document.body.appendChild(anchor);
    const onChoose = vi.fn();

    render(
      <WebLinkChoiceMenu
        open
        url="https://vite.dev/guide"
        host="vite.dev"
        anchor={anchor}
        onOpenChange={vi.fn()}
        onChoose={onChoose}
      />,
    );

    const menu = screen.getByRole("menu", { name: "Open vite.dev" });
    fireEvent.click(
      within(menu).getByRole("menuitemcheckbox", { name: "Always do this" }),
    );
    fireEvent.click(
      within(menu).getByRole("menuitem", { name: "Open in your browser" }),
    );

    expect(onChoose).toHaveBeenCalledWith("external", true);
  });
});
