import { useEffect, useLayoutEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Tooltip } from "@/components/ui/tooltip";

// The last pane can be a list, an editor, or a docked tab strip. Follow the
// corner, not DOM order: an inactive split can stay mounted behind its sibling.
function fitCaptionControls() {
  const headers =
    "#main-content :is(.ui-pane-header, .detail-header, .document-bar, .tph, .settings-panel-bar, .workspace-band-slot)";
  const mounted = new Set<Element>();
  let corner: IntersectionObserver;
  function align() {
    corner?.disconnect();
    corner = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          entry.target.toggleAttribute(
            "data-window-caption",
            entry.isIntersecting,
          );
        }
      },
      {
        // A small inset tolerates fractional split widths and panel borders.
        rootMargin: `0px 0px ${24 - window.innerHeight}px ${12 - window.innerWidth}px`,
      },
    );
    for (const header of mounted) corner.observe(header);
  }
  align();
  function mount(header: Element) {
    if (mounted.has(header) || header.closest('[role="dialog"]')) return;
    mounted.add(header);
    header.setAttribute("data-tauri-drag-region", "");
    corner.observe(header);
  }
  function scan(node: Element) {
    if (node.matches(headers)) mount(node);
    node.querySelectorAll(headers).forEach(mount);
  }
  scan(document.body);
  const changes = new MutationObserver((records) => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (node instanceof Element) scan(node);
      }
    }
    for (const header of mounted) {
      if (header.isConnected) continue;
      mounted.delete(header);
      corner.unobserve(header);
    }
  });
  changes.observe(document.body, { childList: true, subtree: true });
  window.addEventListener("resize", align);
  return () => {
    window.removeEventListener("resize", align);
    changes.disconnect();
    corner.disconnect();
    for (const header of mounted) {
      header.removeAttribute("data-window-caption");
      header.removeAttribute("data-tauri-drag-region");
    }
  };
}

/**
 * The title bar, drawn by the app where the platform's own bar is turned off
 * (Windows: tauri.windows.conf.json). It is the window's drag handle, and
 * double-clicking it maximizes, as a native bar does; minimize, maximize and
 * close sit at its end. Elsewhere the native bar stays and this renders nothing.
 */
export function WindowBar() {
  const [shown, setShown] = useState(
    () =>
      "__TAURI_INTERNALS__" in window &&
      document.documentElement.hasAttribute("data-window-bar"),
  );
  const [maximized, setMaximized] = useState(false);
  useLayoutEffect(() => {
    if (shown && typeof IntersectionObserver !== "undefined") {
      return fitCaptionControls();
    }
  }, [shown]);
  useLayoutEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    if (shown) document.documentElement.dataset.windowBar = "";
    else delete document.documentElement.dataset.windowBar;
    return () => {
      delete document.documentElement.dataset.windowBar;
    };
  }, [shown]);
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const win = getCurrentWindow();
    let active = true;
    let unlisten: (() => void) | undefined;
    const sync = () =>
      void win.isMaximized().then((value) => {
        if (active) setMaximized(value);
      });
    void win
      .isDecorated()
      .then((decorated) => {
        if (!active) return;
        if (decorated) {
          setShown(false);
          return;
        }
        setShown(true);
        sync();
        return win.onResized(sync).then((stop) => {
          if (active) unlisten = stop;
          else stop();
        });
      })
      .catch(() => {
        // No native window to ask: keep whatever bar the platform draws.
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);
  if (!shown) return null;
  const win = getCurrentWindow();
  return (
    <div className="window-bar" data-tauri-drag-region>
      <div className="window-controls">
        <Tooltip content="Minimize" side="bottom">
          <button
            type="button"
            aria-label="Minimize"
            onClick={() => void win.minimize()}
          >
            <DesktopIcon name="Minus" size={14} />
          </button>
        </Tooltip>
        <Tooltip content={maximized ? "Restore" : "Maximize"} side="bottom">
          <button
            type="button"
            aria-label={maximized ? "Restore" : "Maximize"}
            onClick={() => void win.toggleMaximize()}
          >
            <DesktopIcon name={maximized ? "Copy" : "Square"} size={14} />
          </button>
        </Tooltip>
        <Tooltip content="Close" side="bottom">
          <button
            type="button"
            aria-label="Close"
            data-close=""
            onClick={() => void win.close()}
          >
            <DesktopIcon name="X" size={14} />
          </button>
        </Tooltip>
      </div>
    </div>
  );
}
