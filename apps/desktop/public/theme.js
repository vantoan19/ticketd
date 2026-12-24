// Run before module/CSS loading: the webview also starts in its theme,
// sidebar layout preference, Windows bar reservation, and launch vs upgrade mode.
(() => {
  let prefs = null;
  try {
    prefs = JSON.parse(globalThis.localStorage.getItem("ticketd.preferences"));
  } catch {
    // Unreadable preferences follow defaults and the operating system.
  }
  const theme = prefs?.theme ?? "system";
  const dark =
    theme === "dark" ||
    (theme !== "light" &&
      globalThis.matchMedia("(prefers-color-scheme: dark)").matches);
  const root = globalThis.document.documentElement;
  root.dataset.theme = dark ? "dark" : "light";
  root.classList.toggle("dark", dark);
  root.style.colorScheme = dark ? "dark" : "light";
  // Mirrors useSidebarFolded (lib/preferences.ts).
  const sidebar =
    prefs?.sidebar ?? (prefs?.sidebarCollapsed === true ? "folded" : "auto");
  if (
    sidebar === "folded" ||
    (sidebar !== "open" &&
      globalThis.matchMedia("(min-width: 768px) and (max-width: 1179px)")
        .matches)
  ) {
    root.dataset.sidebarCollapsed = "true";
  } else {
    delete root.dataset.sidebarCollapsed;
  }
  // The watchdog can reveal its fallback before application modules load.
  // Use the existing Tauri window APIs here too so its native frame follows
  // the same theme and first-frame mode even if the module graph fails. This
  // never reveals a window; main.tsx does, once these settle (ticketdThemePainted).
  const native = globalThis.__TAURI_INTERNALS__;
  const label = native?.metadata?.currentWindow?.label;
  if (label === "quick-capture") {
    root.dataset.startupFrame = "none";
    globalThis.ticketdStartupMode = "none";
    if (native?.invoke) {
      globalThis.ticketdThemePainted = Promise.allSettled([
        native.invoke("plugin:window|set_theme", {
          label,
          value: theme === "light" || theme === "dark" ? theme : null,
        }),
      ]);
    }
    return;
  }
  // A scratch Browser window has no launch or upgrade frame: only its theme and color.
  if (label?.startsWith("scratch-browser-")) {
    root.dataset.startupFrame = "none";
    globalThis.ticketdStartupMode = "none";
    if (native?.invoke) {
      const background = dark ? "#101010" : "#FFFFFF";
      globalThis.ticketdThemePainted = Promise.allSettled([
        native.invoke("plugin:window|set_theme", {
          label,
          value: theme === "light" || theme === "dark" ? theme : null,
        }),
        native.invoke("plugin:window|set_background_color", {
          label,
          value: background,
        }),
        native.invoke("plugin:webview|set_webview_background_color", {
          label,
          value: background,
        }),
      ]);
    }
    return;
  }
  root.dataset.startupFrame = "launch";
  globalThis.ticketdStartupMode = "launch";
  if (native?.invoke && label) {
    const background = dark ? "#101010" : "#FFFFFF";
    const calls = [
      native.invoke("plugin:window|set_theme", {
        label,
        value: theme === "light" || theme === "dark" ? theme : null,
      }),
      native.invoke("plugin:window|set_background_color", {
        label,
        value: background,
      }),
      native.invoke("plugin:webview|set_webview_background_color", {
        label,
        value: background,
      }),
      Promise.resolve(native.invoke("plugin:window|is_decorated", { label }))
        .then((decorated) => {
          if (decorated === false) root.dataset.windowBar = "";
        })
        .catch(() => {}),
      Promise.resolve(native.invoke("workspace_needs_upgrade"))
        .then((mode) => {
          if (mode === "upgrade" || mode === "waiting") {
            root.dataset.startupFrame = mode;
            globalThis.ticketdStartupMode = mode;
            void root.offsetHeight;
          }
        })
        .catch(() => {}),
    ];
    globalThis.ticketdThemePainted = Promise.allSettled(calls);
  }
})();
