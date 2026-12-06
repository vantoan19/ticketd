import { useEffect } from "react";
import { guardContextMenu } from "@/lib/context-menu-policy";

/**
 * Installs the right-click guard once in the shell: a bubble-phase window
 * listener, so every ContextMenuTarget and native editor has had its turn.
 * Blank chrome gets no raw WebView menu; a selection outside a record opens
 * the selection menu; editable text, previews and Shift+Right-click in a
 * development build keep the native menu.
 */
export function useContextMenuGuard() {
  useEffect(() => {
    const onContextMenu = (event: MouseEvent) =>
      guardContextMenu(event, import.meta.env.DEV);
    window.addEventListener("contextmenu", onContextMenu);
    return () => window.removeEventListener("contextmenu", onContextMenu);
  }, []);
}
