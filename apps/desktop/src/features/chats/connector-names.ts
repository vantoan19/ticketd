import { createContext, useEffect, useState } from "react";
import { pluginFoldersClient } from "@/lib/api/plugin-folders";

const emptyNames: ReadonlyMap<string, string> = new Map();
export const ConnectorNamesContext = createContext(emptyNames);

export function useInstalledConnectorNames(chatId: string, needed: boolean) {
  const [names, setNames] = useState(emptyNames);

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
        setNames(known);
      },
      () => {
        if (active) setNames(emptyNames);
      },
    );
    return () => {
      active = false;
    };
  }, [chatId, needed]);

  return names;
}
