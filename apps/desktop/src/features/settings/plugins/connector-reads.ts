import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { read, updateRead } from "@/lib/workspace-reads";

export const connectorDirectoryRead = read<null, PluginConnector[]>({
  key: "connector-directory",
  call: pluginsClient.list,
  failure: "load connectors",
});

export const connectorToolsRead = read({
  key: "connector-tool-settings",
  call: pluginsClient.tools,
  failure: "load tool settings",
});

export const connectorActivityRead = read({
  key: "connector-activity",
  call: pluginsClient.recentCalls,
  failure: "load recent activity",
});

export const programSourceSignInsRead = read({
  key: "program-source-sign-ins",
  call: pluginsClient.programSourceSignIns,
  failure: "load saved ticket source sign-ins",
});

export function updateConnectorDirectory(updated: PluginConnector) {
  return updateRead(connectorDirectoryRead, null, (current) =>
    current.map((connector) =>
      connector.id === updated.id ? { ...connector, ...updated } : connector,
    ),
  );
}
