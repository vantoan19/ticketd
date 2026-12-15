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

export const previewMotionChanged = "ticketd:preview-motion-changed";

export function installPreviewMotion(motion: string | undefined) {
  if (motion !== "reduced") return;
  // Apply the desktop's own reduced-motion CSS, including its sheet exit rules.
  // A separate stylesheet also invalidates the desktop motion token cache.
  const style = document.createElement("style");
  const rules = Array.from(document.styleSheets)
    .filter(
      (sheet) => !sheet.href || new URL(sheet.href).origin === location.origin,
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
  document.dispatchEvent(new Event(previewMotionChanged));
  return () => {
    style.remove();
    document.dispatchEvent(new Event(previewMotionChanged));
  };
}
