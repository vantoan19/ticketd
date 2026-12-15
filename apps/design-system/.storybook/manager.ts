import {
  Bot,
  BookOpen,
  Home,
  LayoutList,
  MousePointer2,
  Circle,
  TextCursorInput,
  Type,
  type LucideIcon,
} from "lucide-react";
import { addons } from "storybook/manager-api";
import { createElement } from "react";
import { GLOBALS_UPDATED, SET_GLOBALS } from "storybook/internal/core-events";
import { catalogThemes } from "./themes";

const icons: Record<string, LucideIcon> = {
  "overview--docs": Home,
  "foundations-color-and-type--docs": Type,
  "components-button": MousePointer2,
  "interaction-patterns-edit": TextCursorInput,
  "product-examples-tickets": LayoutList,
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
          size: Icon === Circle ? 8 : 15,
          strokeWidth: 1.6,
          "aria-hidden": true,
        }),
        item.name,
      );
    },
  },
});

addons.register("ticketd/theme", (api) => {
  function sync({ globals }: { globals: { theme?: string } }) {
    const mode = globals.theme === "dark" ? "dark" : "light";
    if (document.documentElement.dataset.theme === mode) return;
    document.documentElement.dataset.theme = mode;
    api.setOptions({ theme: catalogThemes[mode] });
  }
  api.on(SET_GLOBALS, sync);
  api.on(GLOBALS_UPDATED, sync);
});
