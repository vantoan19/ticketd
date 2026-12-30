import { getCurrentWindow } from "@tauri-apps/api/window";

declare global {
  interface Window {
    /** Set by public/theme.js: settles once the native frame has the stored theme. */
    ticketdThemePainted?: Promise<unknown>;
  }
}

export const windowBoot = {
  /**
   * The desktop starts hidden so its stored theme is painted before showing;
   * theme.js paints it, so the window can show before the app's modules load.
   */
  async show() {
    if (!(await windowBoot.reveal())) return;
    await getCurrentWindow().emitTo(
      { kind: "App" },
      "ticketd://startup-revealed",
    );
  },
  /** Shows the window once its theme is painted, without announcing startup. False outside the desktop shell. */
  async reveal() {
    if (window.ticketdThemePainted) await window.ticketdThemePainted;
    if (!("__TAURI_INTERNALS__" in window)) return false;
    await getCurrentWindow().show();
    return true;
  },
  /**
   * Tells the native startup watchdog the application modules loaded. Shown
   * and booted are separate: the window shows first, then the app loads.
   */
  async booted() {
    if (!("__TAURI_INTERNALS__" in window)) return;
    await getCurrentWindow().emitTo(
      { kind: "App" },
      "ticketd://startup-booted",
    );
  },
  /** Sets the native window title. Best effort, like `setTheme`. */
  async setTitle(title: string) {
    try {
      await getCurrentWindow().setTitle(title);
    } catch {
      // No native window, or the platform ignores the request.
    }
  },
};
