import { readFileSync } from "node:fs";
import path from "node:path";
import { defineConfig, type Plugin } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const ICON_SVG_OPEN =
  '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">';

function stripIconSvgWrapper(): Plugin {
  return {
    name: "strip-icon-svg-wrapper",
    enforce: "post",
    transform(code, id) {
      if (
        !id
          .replaceAll("\\", "/")
          .match(/\/assets\/icons\/svg\/[^/]+\.svg\?raw$/)
      ) {
        return null;
      }
      const match = code.match(/^export default ([\s\S]+?);?\s*$/);
      if (!match?.[1]) return null;
      let raw: unknown;
      try {
        raw = JSON.parse(match[1]);
      } catch {
        return null;
      }
      if (typeof raw !== "string") return null;
      const trimmed = raw.trimEnd();
      if (!trimmed.startsWith(ICON_SVG_OPEN) || !trimmed.endsWith("</svg>")) {
        return null;
      }
      const inner = trimmed.slice(ICON_SVG_OPEN.length, -"</svg>".length);
      return { code: `export default ${JSON.stringify(inner)};`, map: null };
    },
  };
}

const { version } = JSON.parse(
  readFileSync(path.resolve(import.meta.dirname, "package.json"), "utf8"),
) as { version: string };

export default defineConfig({
  define: { __APP_VERSION__: JSON.stringify(version) },
  plugins: [react(), tailwindcss(), stripIconSvgWrapper()],
  resolve: { alias: { "@": path.resolve(import.meta.dirname, "./src") } },
  clearScreen: false,
  test: {
    // Timeouts only guard against a hang. The default five seconds is too close to how
    // long a whole-App test takes when every file starts at once on a busy machine, and
    // a test that times out keeps running into the ones after it.
    testTimeout: 60_000,
    hookTimeout: 60_000,
    setupFiles: ["./src/test/setup.ts"],
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
