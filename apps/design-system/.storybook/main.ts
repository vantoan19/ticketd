import type { StorybookConfig } from "@storybook/react-vite";
import { readFileSync } from "node:fs";

// The manager runs outside Vite's preview iframe. Share just the desktop
// fonts and token blocks, leaving Tailwind and desktop layout in the iframe.
function managerHead(head = "") {
  const css = readFileSync(
    new URL("../../desktop/src/styles.css", import.meta.url),
    "utf8",
  );
  const start = css.indexOf("@font-face");
  const end = css.indexOf("@theme inline");
  if (start < 0 || end <= start)
    throw new Error("Missing desktop font and theme definitions");
  const navigation = readFileSync(
    new URL("./manager.css", import.meta.url),
    "utf8",
  );
  return `${head}<style>${css.slice(start, end)}\n${navigation}</style>`;
}

const config: StorybookConfig = {
  framework: "@storybook/react-vite",
  managerHead,
  staticDirs: [
    { from: "../../desktop/public/notices", to: "/notices" },
    { from: "../../desktop/public/wordmark", to: "/wordmark" },
    { from: "../../desktop/src/assets/fonts", to: "/assets/fonts" },
    { from: "../../docs/src/art/brand", to: "/brand" },
  ],
  stories: [
    "../Overview.mdx",
    "../Foundations.mdx",
    "../Button.mdx",
    "../../desktop/src/**/*.stories.tsx",
    "../*.stories.tsx",
    "../DevelopingWithAI.mdx",
    "../Coverage.mdx",
  ],
  addons: [
    "@storybook/addon-docs",
    ...(process.env.STORYBOOK_MCP === "1" ? ["@storybook/addon-mcp"] : []),
    ...(process.env.STORYBOOK_VITEST === "1"
      ? ["@storybook/addon-vitest"]
      : []),
  ],
  features: { sidebarOnboardingChecklist: false },
  core: { disableTelemetry: true, disableWhatsNewNotifications: true },
};

export default config;
