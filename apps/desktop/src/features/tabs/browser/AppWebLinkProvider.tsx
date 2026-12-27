import type { ReactNode } from "react";
import { useScratchBrowserClient } from "@/lib/api/scratch-browser";
import { WebLinkNavigationProvider } from "../web-link-routing";

/**
 * App-wide web link routing: links outside a Chat, ticket or Plan follow the
 * same ask/preference rules as inside one, and "Open in ticketd" opens a
 * scratch Browser window. Main objects nest their own provider for their tabs.
 */
export function AppWebLinkProvider({ children }: { children: ReactNode }) {
  const scratch = useScratchBrowserClient();
  return (
    <WebLinkNavigationProvider onOpenInApp={(url) => scratch.open(url)}>
      {children}
    </WebLinkNavigationProvider>
  );
}
