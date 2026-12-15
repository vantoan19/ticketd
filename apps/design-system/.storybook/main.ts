import type { StorybookConfig } from "@storybook/react-vite";

const config: StorybookConfig = {
  framework: "@storybook/react-vite",
  stories: [
    "../Overview.mdx",
    "../Foundations.mdx",
    "../*.stories.tsx",
    "../../desktop/src/**/*.stories.tsx",
  ],
  addons: [
    "@storybook/addon-docs",
    "@storybook/addon-mcp",
    ...(process.env.STORYBOOK_VITEST === "1"
      ? ["@storybook/addon-vitest"]
      : []),
  ],
  core: { disableTelemetry: true },
};

export default config;
