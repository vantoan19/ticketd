export type ThemePreference = "light" | "dark" | "system";

export function resolveTheme(
  preference: ThemePreference | undefined,
  systemDark: boolean,
) {
  return preference === "dark" || (preference === "system" && systemDark)
    ? "dark"
    : "light";
}

export const systemThemeQuery = "(prefers-color-scheme: dark)";

function viewport(width: number, height: number, type: "desktop" | "mobile") {
  return {
    name: width + " × " + height,
    styles: { width: width + "px", height: height + "px" },
    type,
  };
}

export const viewports = {
  desktop: viewport(1440, 900, "desktop"),
  laptop: viewport(1280, 800, "desktop"),
  compact: viewport(1024, 768, "desktop"),
  narrow: viewport(480, 600, "mobile"),
  stress: viewport(390, 844, "mobile"),
};
