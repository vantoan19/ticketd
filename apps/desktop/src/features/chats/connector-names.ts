import { createContext, useEffect, useState } from "react";
import { pluginFoldersClient, type PluginLogo } from "@/lib/api/plugin-folders";
import { connectorLogos } from "@/features/settings/plugins/connector-logos";

const emptyNames: ReadonlyMap<string, string> = new Map();
const emptyLogos: ReadonlyMap<string, PluginLogo> = new Map();
export const ConnectorNamesContext = createContext(emptyNames);

export function useInstalledConnectorNames(chatId: string, needed: boolean) {
  const [installed, setInstalled] = useState({
    names: emptyNames,
    logos: emptyLogos,
  });

  useEffect(() => {
    if (!needed) return;
    let active = true;
    void pluginFoldersClient.list().then(
      (installed) => {
        if (!active) return;
        const known = new Map<string, string>();
        for (const { connectors } of installed) {
          for (const { id, name } of Object.values(connectors ?? {})) {
            known.set(id, name);
          }
        }
        setInstalled({ names: known, logos: connectorLogos(installed) });
      },
      () => {
        if (active) setInstalled({ names: emptyNames, logos: emptyLogos });
      },
    );
    return () => {
      active = false;
    };
  }, [chatId, needed]);

  return installed;
}
