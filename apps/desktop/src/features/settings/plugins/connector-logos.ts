import { createContext, useEffect, useState } from "react";
import {
  pluginFoldersClient,
  type InstalledPlugin,
  type PluginLogo,
  type PluginLogos,
} from "@/lib/api/plugin-folders";

const none: ReadonlyMap<string, PluginLogo> = new Map();

/** The logo of each plugin connector, by id. A removed plugin has none. */
export const ConnectorLogosContext = createContext(none);

/** A plugin's images: what a connector of it shows is its own logo, else the plugin's. */
export function connectorLogo(
  logos: PluginLogos | undefined,
  server: string,
): PluginLogo | undefined {
  return logos?.servers[server] ?? logos?.plugin ?? undefined;
}

export function connectorLogos(installed: readonly InstalledPlugin[]) {
  const known = new Map<string, PluginLogo>();
  for (const { connectors, logos } of installed) {
    for (const [name, { id }] of Object.entries(connectors ?? {})) {
      const logo = connectorLogo(logos, name);
      if (logo) known.set(id, logo);
    }
  }
  return known;
}

/** Reads the installed plugins when a screen shows a plugin connector. */
export function useInstalledConnectorLogos(needed: boolean) {
  const [logos, setLogos] = useState(none);
  useEffect(() => {
    if (!needed) return;
    let active = true;
    void pluginFoldersClient.list().then(
      (installed) => {
        if (active) setLogos(connectorLogos(installed));
      },
      () => {
        if (active) setLogos(none);
      },
    );
    return () => {
      active = false;
    };
  }, [needed]);
  return logos;
}
