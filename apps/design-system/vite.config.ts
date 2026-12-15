import { storybookTest } from "@storybook/addon-vitest/vitest-plugin";
import { defineConfig } from "vitest/config";
import { resolve } from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { "@": resolve(import.meta.dirname, "../desktop/src") },
  },
  test: {
    environment: "jsdom",
    projects: [
      { extends: true, test: { name: "unit" } },
      {
        extends: true,
        plugins: [storybookTest({ storybookUrl: "http://127.0.0.1:6006" })],
        test: {
          name: "storybook",
          setupFiles: ["./.storybook/vitest.setup.ts"],
        },
      },
    ],
  },
});
