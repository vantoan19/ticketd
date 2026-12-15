import {
  DocsContainer,
  type DocsContainerProps,
} from "@storybook/addon-docs/blocks";
import type { Preview } from "@storybook/react-vite";
import { useLayoutEffect, useState, type PropsWithChildren } from "react";
import { GLOBALS_UPDATED } from "storybook/internal/core-events";
import "./preview.css";
import { catalogThemes } from "./themes";
import { CatalogTheme } from "../theme";
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";

// Match the desktop's token and utility selectors, including content portalled
// to body. The native theme preference and window client stay out of the preview.
function useDesktopTheme(dark: boolean) {
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = dark ? "dark" : "light";
    root.classList.toggle("dark", dark);
  }, [dark]);
}

const preview: Preview = {
  // Only reviewed examples opt into agent discovery.
  tags: ["!manifest"],
  globalTypes: {
    theme: {
      description: "Desktop theme",
      toolbar: {
        icon: "mirror",
        items: [
          { value: "light", title: "Light" },
          { value: "dark", title: "Dark" },
        ],
        dynamicTitle: true,
      },
    },
  },
  initialGlobals: { theme: "light" },
  parameters: {
    options: {
      storySort: {
        order: [
          "Overview",
          "Foundations",
          "Components",
          "Interaction Patterns",
          "Product Examples",
          "Developing with AI",
        ],
      },
    },
    docs: {
      // Standalone MDX pages have no story to decorate. Read the toolbar directly.
      container: function ThemedDocs({
        context,
        children,
      }: PropsWithChildren<DocsContainerProps>) {
        const { channel } = context;
        const [dark, setDark] = useState(
          () => channel.last(GLOBALS_UPDATED)?.[0]?.globals.theme === "dark",
        );
        useLayoutEffect(() => {
          function update({ globals }: { globals: { theme?: string } }) {
            setDark(globals.theme === "dark");
          }
          channel.on(GLOBALS_UPDATED, update);
          return () => channel.off(GLOBALS_UPDATED, update);
        }, [channel]);
        useDesktopTheme(dark);
        return (
          <DocsContainer
            context={context}
            theme={dark ? catalogThemes.dark : catalogThemes.light}
          >
            <CatalogTheme value={dark ? "dark" : "light"}>
              {children}
            </CatalogTheme>
          </DocsContainer>
        );
      },
    },
    backgrounds: { disable: true },
    layout: "centered",
  },
  decorators: [
    function Desktop(Story, context) {
      useDesktopTheme(context.globals.theme === "dark");
      return (
        <MotionProvider>
          <TooltipProvider>
            <Story />
          </TooltipProvider>
        </MotionProvider>
      );
    },
  ],
};

export default preview;
