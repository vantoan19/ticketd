import type { PluginIdentity } from "@/lib/api/plugin-folders";

const UNKNOWN = "Publisher not listed";

function versions(before: string | null | undefined, after: string | null) {
  if (before && after && before !== after)
    return `Version ${before} to ${after}`;
  if (after) return `Version ${after}`;
  return before && `Version ${before} to no version`;
}

/** Who made it and which version: "Harbor Software · Version 2.4.1". */
export function pluginByline(
  plugin: PluginIdentity,
  previous?: PluginIdentity,
) {
  return [
    plugin.publisher ?? UNKNOWN,
    versions(previous?.version, plugin.version),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** The same facts as a line under the plugin's own title. */
export function pluginCredit(plugin: PluginIdentity) {
  return plugin.publisher ? `By ${pluginByline(plugin)}` : pluginByline(plugin);
}
