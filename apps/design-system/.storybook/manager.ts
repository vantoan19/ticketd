import {
  Bot,
  BookOpen,
  Home,
  LayoutList,
  MousePointer2,
  Circle,
  RotateCcw,
  Columns2,
  TextCursorInput,
  Type,
  type LucideIcon,
} from "lucide-react";
import { Button } from "storybook/internal/components";
import {
  resolveTheme,
  systemThemeQuery,
  type ThemePreference,
} from "../preview-settings";
import { addons, types } from "storybook/manager-api";
import { createElement } from "react";
import { GLOBALS_UPDATED, SET_GLOBALS } from "storybook/internal/core-events";
import { catalogThemes } from "./themes";

const icons: Record<string, LucideIcon> = {
  "overview--docs": Home,
  "foundations-color-and-type--docs": Type,
  "components-button": MousePointer2,
  "interaction-patterns-edit": TextCursorInput,
  "product-examples-tickets": LayoutList,
  "scenario-patterns-compare": Columns2,
  "developing-with-ai--docs": Bot,
};

addons.setConfig({
  theme: catalogThemes.light,
  layout: { showPanel: false },
  sidebar: {
    renderLabel(item, _api, context) {
      if (context?.location === "bottom-bar" || item.type === "root")
        return item.name;
      const Icon = icons[item.id] ?? (item.type === "docs" ? BookOpen : Circle);
      return createElement(
        "span",
        { className: "catalog-label" },
        createElement(Icon, {
          size: Icon === Circle ? 8 : 14,
          "aria-hidden": true,
        }),
        item.name,
      );
    },
  },
});

addons.register("ticketd/theme", (api) => {
  const system = window.matchMedia(systemThemeQuery);
  let preference: ThemePreference = "light";
  function apply() {
    const mode = resolveTheme(preference, system.matches);
    const root = document.documentElement;
    if (
      root.dataset.theme === mode &&
      root.dataset.themePreference === preference
    )
      return;
    root.dataset.theme = mode;
    root.dataset.themePreference = preference;
    api.setOptions({
      theme: {
        ...catalogThemes[mode],
        brandUrl: "./?path=/docs/overview--docs&globals=theme:" + preference,
      },
    });
  }
  function sync({ globals }: { globals: { theme?: ThemePreference } }) {
    preference = globals.theme ?? "light";
    apply();
  }
  system.addEventListener("change", apply);
  api.on(SET_GLOBALS, sync);
  api.on(GLOBALS_UPDATED, sync);

  addons.add("ticketd/reset", {
    type: types.TOOL,
    title: "Reset preview",
    match: ({ viewMode }) => viewMode === "story",
    render: () =>
      createElement(
        Button,
        {
          ariaLabel: "Reset preview and controls",
          variant: "ghost",
          size: "small",
          onClick: () => {
            const story = api.getCurrentStoryData();
            if (story?.type !== "story") return;
            // Open the same story without inherited arguments or globals. A new
            // manager also restores native zoom and discards the running example.
            location.assign(
              api.getStoryHrefs(story.id, {
                inheritArgs: false,
                inheritGlobals: false,
              }).managerHref,
            );
          },
        },
        createElement(RotateCcw, { size: 14, "aria-hidden": true }),
      ),
  });
});
