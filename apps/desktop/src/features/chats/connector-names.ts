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
        for (const { folder } of installed) {
          const prefix = `plugin:${folder.name.replaceAll(".", "-")}:`;
          for (const server of folder.servers) {
            const name =
              folder.servers.length === 1 ? folder.display_name : server.name;
            known.set(prefix + server.name, name);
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
