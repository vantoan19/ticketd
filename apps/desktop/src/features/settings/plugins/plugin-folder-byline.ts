import type { PluginIdentity } from "@/lib/api/plugin-folders";

export function pluginByline(folder: PluginIdentity) {
  return [
    folder.publisher ?? "Publisher not listed",
    folder.version && `Version ${folder.version}`,
  ]
    .filter(Boolean)
    .join(" · ");
}
