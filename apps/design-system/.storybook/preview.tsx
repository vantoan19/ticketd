import {
  DocsContainer,
  type DocsContainerProps,
} from "@storybook/addon-docs/blocks";
import type { Preview } from "@storybook/react-vite";
import { useLayoutEffect, useState, type PropsWithChildren } from "react";
import { GLOBALS_UPDATED, SET_GLOBALS } from "storybook/internal/core-events";
import { MotionConfig } from "motion/react";
import "./preview.css";
import { catalogThemes } from "./themes";
import { CatalogTheme, CatalogThemePreference } from "../theme";
import {
  installPreviewMotion,
  observeDocsTheme,
  resolveTheme,
  systemThemeQuery,
  viewports,
  type ThemePreference,
} from "../preview-settings";
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";

type Settings = { theme?: ThemePreference; motion?: string };

function docsSettings(context: DocsContainerProps["context"]): Settings {
  const [story] = context.componentStories();
  return story
    ? context.getStoryContext(story).globals
    : (context.channel.last(GLOBALS_UPDATED)?.[0]?.globals ??
        context.channel.last(SET_GLOBALS)?.[0]?.globals ??
        {});
}

function useDesktopTheme({ theme = "light", motion }: Settings) {
  const [systemDark, setDark] = useState(
    () => window.matchMedia(systemThemeQuery).matches,
  );
  useLayoutEffect(() => {
    const media = window.matchMedia(systemThemeQuery);
    const update = () => setDark(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  const [parentTheme, setParentTheme] = useState<"light" | "dark">();
  useLayoutEffect(
    () => observeDocsTheme(window.frameElement, setParentTheme),
    [],
  );
  const mode = parentTheme ?? resolveTheme(theme, systemDark);
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = mode;
    root.classList.toggle("dark", mode === "dark");
  }, [mode]);
  useLayoutEffect(() => installPreviewMotion(motion), [motion]);
  return mode;
}

const preview: Preview = {
  tags: ["!manifest"],
  globalTypes: {
    theme: {
      description: "Desktop theme",
      toolbar: {
        icon: "mirror",
        items: [
          { value: "light", title: "Light" },
          { value: "dark", title: "Dark" },
          { value: "system", title: "System" },
        ],
        dynamicTitle: true,
      },
    },
    motion: {
      description: "Motion preference",
      toolbar: {
        icon: "timer",
        items: [
          { value: "system", title: "System motion" },
          { value: "reduced", title: "Reduced motion" },
        ],
      },
    },
  },
  initialGlobals: { theme: "light", motion: "system" },
  parameters: {
    viewport: { options: viewports },
    options: {
      storySort: {
        order: [
          "Overview",
          "Foundations",
          "Components",
          "Product Components",
          "Layout Patterns",
          "Interaction Patterns",
          "Scenario Patterns",
          "Product Examples",
          "Developing with AI",
          "Coverage",
        ],
      },
    },
    docs: {
      container: function ThemedDocs({
        context,
        children,
      }: PropsWithChildren<DocsContainerProps>) {
        const { channel } = context;
        // Embedded previews also publish globals. Read the Docs store so a
        // child mounting with its defaults cannot reset the page.
        const [settings, setSettings] = useState<Settings>(() =>
          docsSettings(context),
        );
        useLayoutEffect(() => {
          const update = () => setSettings(docsSettings(context));
          channel.on(GLOBALS_UPDATED, update);
          return () => channel.off(GLOBALS_UPDATED, update);
        }, [channel, context]);
        const mode = useDesktopTheme(settings);
        return (
          <DocsContainer context={context} theme={catalogThemes[mode]}>
            <CatalogThemePreference value={settings.theme ?? "light"}>
              <CatalogTheme value={mode}>{children}</CatalogTheme>
            </CatalogThemePreference>
          </DocsContainer>
        );
      },
    },
    backgrounds: { disable: true },
    layout: "centered",
  },
  decorators: [
    function Desktop(Story, context) {
      const mode = useDesktopTheme(context.globals);
      return (
        <CatalogThemePreference value={context.globals.theme ?? "light"}>
          <CatalogTheme value={mode}>
            <MotionProvider>
              <MotionConfig
                reducedMotion={
                  context.globals.motion === "reduced" ? "always" : "user"
                }
              >
                <TooltipProvider>
                  <Story />
                </TooltipProvider>
              </MotionConfig>
            </MotionProvider>
          </CatalogTheme>
        </CatalogThemePreference>
      );
    },
  ],
};
export default preview;
