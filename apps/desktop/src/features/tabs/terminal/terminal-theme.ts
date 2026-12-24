import type { ITheme } from "@xterm/xterm";

const DEFAULT_FONT_FAMILY =
  '"Geist Mono", ui-monospace, SFMono-Regular, "Roboto Mono", monospace';
const DEFAULT_FONT_SIZE = 14;
const TARGET_LINE_HEIGHT_PX = 22;

function readToken(style: CSSStyleDeclaration, token: string): string {
  return style.getPropertyValue(token).trim();
}

function isDarkContext(element: Element): boolean {
  const preview = element.closest("[data-theme-preview]");
  if (preview) {
    return preview.getAttribute("data-theme-preview") === "dark";
  }
  return document.documentElement.dataset.theme === "dark";
}

/**
 * Builds an xterm color theme strictly from ticketd's live CSS custom property
 * tokens so Light and Dark mode update dynamically with zero hardcoded hex values.
 */
export function readTerminalTheme(element: Element): ITheme {
  const style = window.getComputedStyle(element);
  const dark = isDarkContext(element);
  const background =
    readToken(style, dark ? "--background" : "--surface") ||
    readToken(style, "--surface");
  const foreground = readToken(style, "--foreground");
  const cursor = readToken(style, "--teal");
  const selectionBackground = readToken(style, "--accent");
  const muted = readToken(style, "--muted-foreground");
  const disabled = readToken(style, "--disabled-foreground");
  const red = readToken(style, "--destructive");
  const brightRed = readToken(style, "--tag-red-mark") || red;
  const green = readToken(style, "--icon-positive");
  const brightGreen = readToken(style, "--status-ready") || green;
  const yellow = readToken(style, "--icon-caution");
  const brightYellow = readToken(style, "--status-blocked") || yellow;
  const blue = readToken(style, "--link-foreground");
  const brightBlue = readToken(style, "--interactive") || blue;
  const magenta = readToken(style, "--violet");
  const brightMagenta = readToken(style, "--tag-purple-mark") || magenta;
  const cyan = readToken(style, "--teal");
  const brightCyan = readToken(style, "--tag-teal-mark") || cyan;

  const theme: ITheme = {};
  if (background) {
    theme.background = background;
    theme.cursorAccent = background;
  }
  if (foreground) {
    theme.foreground = foreground;
    theme.selectionForeground = foreground;
    theme.brightWhite = foreground;
  }
  const black = dark ? readToken(style, "--surface") || background : foreground;
  if (black) {
    theme.black = black;
  }
  if (cursor) theme.cursor = cursor;
  if (selectionBackground) theme.selectionBackground = selectionBackground;
  if (disabled) theme.brightBlack = disabled;
  if (red) theme.red = red;
  if (brightRed) theme.brightRed = brightRed;
  if (green) theme.green = green;
  if (brightGreen) theme.brightGreen = brightGreen;
  if (yellow) theme.yellow = yellow;
  if (brightYellow) theme.brightYellow = brightYellow;
  if (blue) theme.blue = blue;
  if (brightBlue) theme.brightBlue = brightBlue;
  if (magenta) theme.magenta = magenta;
  if (brightMagenta) theme.brightMagenta = brightMagenta;
  if (cyan) theme.cyan = cyan;
  if (brightCyan) theme.brightCyan = brightCyan;
  if (muted) theme.white = muted;
  return theme;
}

export function readTerminalTypography(element: Element): {
  fontFamily: string;
  fontSize: number;
  lineHeight: number;
} {
  const style = window.getComputedStyle(element);
  const fontFamily = readToken(style, "--font-mono") || DEFAULT_FONT_FAMILY;
  const rawSize = Number.parseFloat(readToken(style, "--text-body"));
  const fontSize =
    Number.isFinite(rawSize) && rawSize > 0 ? rawSize : DEFAULT_FONT_SIZE;
  return {
    fontFamily,
    fontSize,
    // A hidden stage measures 0: assume a typical mono `normal` height (1.25 em).
    lineHeight: terminalLineHeight(
      measureCellHeight(element, fontFamily, fontSize) || fontSize * 1.25,
    ),
  };
}

/**
 * xterm multiplies its `lineHeight` by the measured cell height (the mono font's
 * `line-height: normal`, about 17px at 14px), not by the font size, so the
 * design's 22px rows need 22 / cellHeight. Never below 1: xterm clips glyphs.
 */
export function terminalLineHeight(
  cellHeightPx: number,
  targetPx = TARGET_LINE_HEIGHT_PX,
): number {
  if (!Number.isFinite(cellHeightPx) || cellHeightPx <= 0) return 1;
  return Math.max(1, targetPx / cellHeightPx);
}

/** The height xterm's CharSizeService sees: a run of "W" at `line-height: normal`. */
function measureCellHeight(
  element: Element,
  fontFamily: string,
  fontSize: number,
): number {
  const probe = document.createElement("span");
  probe.textContent = "W".repeat(32);
  probe.setAttribute("aria-hidden", "true");
  Object.assign(probe.style, {
    position: "absolute",
    visibility: "hidden",
    whiteSpace: "pre",
    fontFamily,
    fontSize: `${fontSize}px`,
    lineHeight: "normal",
  });
  element.appendChild(probe);
  const height = probe.getBoundingClientRect().height;
  probe.remove();
  return height;
}
