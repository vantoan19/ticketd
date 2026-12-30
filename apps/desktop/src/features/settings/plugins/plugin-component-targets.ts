import type {
  InstalledPlugin,
  PluginFolderServer,
} from "@/lib/api/plugin-folders";
import type { PluginConnector } from "@/lib/api/plugins";
import type { SourceEntry } from "@/lib/api/sources";

export function installedConnector(
  plugin: InstalledPlugin,
  server: PluginFolderServer,
  connectors: readonly PluginConnector[],
) {
  const listed = plugin.connectors?.[server.name];
  if (!listed || plugin.removal_pending) return;
  const [connector, other] = connectors.filter(({ id }) => id === listed.id);
  if (
    !other &&
    connector?.plugin_name === plugin.folder.name &&
    connector.server_name === server.name
  )
    return connector;
}

export function savedPluginSource(
  plugin: InstalledPlugin,
  server: PluginFolderServer,
  sources: readonly SourceEntry[],
) {
  const provider = server.program && server.tickets?.id;
  if (!provider || plugin.removal_pending) return;
  return savedSourceMatching(
    sources,
    (entry) =>
      entry.source.provider === provider &&
      entry.plugin_name === plugin.folder.display_name &&
      // Source approvals include the folder revision followed by the install generation.
      entry.plugin_approval_revision?.startsWith(`${plugin.revision}@`) ===
        true,
  );
}

export function savedLinearSource(sources: readonly SourceEntry[]) {
  return savedSourceMatching(
    sources,
    (entry) =>
      entry.source.provider === "linear" &&
      !entry.plugin_name &&
      entry.extension?.bundled !== false,
  );
}

function savedSourceMatching(
  sources: readonly SourceEntry[],
  match: (entry: SourceEntry) => boolean,
) {
  const [entry, other] = sources.filter(
    (entry) => entry.saved?.provider === entry.source.provider && match(entry),
  );
  const id = entry?.saved?.id;
  if (
    !other &&
    id &&
    sources.filter(({ saved }) => saved?.id === id).length === 1
  )
    return entry;
}
