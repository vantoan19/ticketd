import { create, themes } from "storybook/theming";

// Storybook derives additional colors from concrete values. Resolve the
// desktop's two preview palettes once in each document, including aliases.
function fromDesktop(base: "light" | "dark") {
  const sample = document.createElement("span");
  sample.dataset.themePreview = base;
  document.documentElement.append(sample);
  const style = getComputedStyle(sample);
  const token = (name: string) => style.getPropertyValue("--" + name).trim();
  try {
    // The jsdom test runner does not load the desktop stylesheet.
    if (!token("foreground")) return themes[base];
    const ink = token("foreground");
    const muted = token("muted-foreground");
    const surface = token("surface");
    const border = token("border");
    return create({
      base,
      fontBase: "Geist, system-ui, sans-serif",
      fontCode: token("font-mono"),
      colorPrimary: ink,
      colorSecondary: ink,
      appBg: token("background"),
      appContentBg: surface,
      appPreviewBg: surface,
      appHoverBg: token("hover"),
      appBorderColor: border,
      appBorderRadius: parseFloat(token("radius-card")),
      textColor: ink,
      textMutedColor: muted,
      textInverseColor: token("primary-foreground"),
      barBg: surface,
      barTextColor: muted,
      barHoverColor: ink,
      barSelectedColor: ink,
      buttonBg: token("card"),
      buttonBorder: border,
      booleanBg: token("accent"),
      booleanSelectedBg: token("card"),
      inputBg: token("card"),
      inputBorder: token("input"),
      inputTextColor: ink,
      inputBorderRadius: parseFloat(token("radius")),
      brandTitle: "ticketd Design System",
      brandUrl: "./?path=/docs/overview--docs&globals=theme:" + base,
      brandTarget: "_self",
    });
  } finally {
    sample.remove();
  }
}

export const catalogThemes = {
  light: fromDesktop("light"),
  dark: fromDesktop("dark"),
};
