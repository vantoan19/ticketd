import type { PluginProgram } from "@/lib/api/plugin-folders";

export function programCommand(program: PluginProgram) {
  return [program.command, ...program.args]
    .map((argument) => JSON.stringify(argument))
    .join(" ");
}
