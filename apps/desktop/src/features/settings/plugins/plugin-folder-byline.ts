import type { PluginFolder } from "@/lib/api/plugin-folders";

export function pluginByline(folder: PluginFolder) {
  return [
    folder.publisher ?? "Publisher not listed",
    folder.version && `Version ${folder.version}`,
  ]
    .filter(Boolean)
    .join(" · ");
}
