import type { StorybookConfig } from "@storybook/react-vite";

const config: StorybookConfig = {
  framework: "@storybook/react-vite",
  stories: [
    "../Overview.mdx",
    "../DevelopingWithAI.mdx",
    "../Foundations.mdx",
    "../*.stories.tsx",
    "../../desktop/src/**/*.stories.tsx",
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
