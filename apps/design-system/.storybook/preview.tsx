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
  resolveTheme,
  systemThemeQuery,
  viewports,
  type ThemePreference,
} from "../preview-settings";
import { MotionProvider } from "@/components/ui/motion";
import { TooltipProvider } from "@/components/ui/tooltip";

type Settings = { theme?: ThemePreference; motion?: string };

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
  const mode = resolveTheme(theme, systemDark);
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = mode;
    root.classList.toggle("dark", mode === "dark");
  }, [mode]);
  useLayoutEffect(() => {
    if (motion !== "reduced") return;
    // Apply the desktop's own reduced-motion CSS, including its sheet exit rules.
    // A separate stylesheet also invalidates the desktop motion token cache.
    const style = document.createElement("style");
    const rules = Array.from(document.styleSheets)
      .filter(
        (sheet) =>
          !sheet.href || new URL(sheet.href).origin === location.origin,
      )
      .flatMap((sheet) => Array.from(sheet.cssRules))
      .filter(
        (rule): rule is CSSMediaRule =>
          rule instanceof CSSMediaRule &&
          rule.conditionText === "(prefers-reduced-motion: reduce)",
      );
    style.textContent = rules
      .flatMap((rule) => Array.from(rule.cssRules, (child) => child.cssText))
      .join("\n");
    document.head.append(style);
    return () => style.remove();
  }, [motion]);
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
        const [settings, setSettings] = useState<Settings>(
          () =>
            channel.last(GLOBALS_UPDATED)?.[0]?.globals ??
            channel.last(SET_GLOBALS)?.[0]?.globals ??
            {},
        );
        useLayoutEffect(() => {
          function update({ globals }: { globals: Settings }) {
            setSettings(globals);
          }
          channel.on(GLOBALS_UPDATED, update);
          return () => channel.off(GLOBALS_UPDATED, update);
        }, [channel]);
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
