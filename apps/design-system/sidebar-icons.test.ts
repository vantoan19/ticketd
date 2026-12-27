import {
  Bookmark,
  BookOpen,
  Component,
  Folder,
  Search,
  Tags,
} from "lucide-react";
import { expect, it } from "vitest";
import { sidebarIcon } from "./.storybook/sidebar-icons";

it("distinguishes component families from their docs and example rows", () => {
  expect(sidebarIcon("components-search-input", "component")).toBe(Search);
  expect(sidebarIcon("product-components-tag-picker", "component")).toBe(Tags);
  expect(sidebarIcon("components-search-input--docs", "docs")).toBe(BookOpen);
  expect(sidebarIcon("components-search-input--filter", "story")).toBe(
    Bookmark,
  );
});

it("gives new components and groups an icon before they get a custom one", () => {
  expect(sidebarIcon("components-new-control", "component")).toBe(Component);
  expect(sidebarIcon("components-new-group", "group")).toBe(Folder);
});
