/** Startup frame mode chosen by `public/theme.js` before application bundles load. */
export type StartupFrameMode = "launch" | "upgrade" | "waiting" | "none";

declare global {
  interface Window {
    /** Set by `public/theme.js` synchronously before revealing the desktop window. */
    ticketdStartupMode?: StartupFrameMode;
  }
}

function parseStartupMode(value: unknown): StartupFrameMode {
  if (value === "launch" || value === "upgrade" || value === "waiting") {
    return value;
  }
  return "none";
}

/** Returns the static frame mode active on boot (`"none"` outside desktop startup). */
export function startupMode(): StartupFrameMode {
  return parseStartupMode(
    window.ticketdStartupMode ?? document.documentElement.dataset.startupFrame,
  );
}

/** True when `public/theme.js` painted the static normal-launch shell on Frame 1. */
export function hadStaticLaunchFrame(): boolean {
  return startupMode() === "launch";
}
