import type { DesktopIconName } from "@/components/ui/desktop-icon";
import type { ItemName } from "@/lib/api/bindings/ItemName";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginProgram,
} from "@/lib/api/plugin-folders";

type Tools = PluginFolderServer["tools"];

/** The same name the connector gets once the plugin is added. */
export function serviceName(folder: PluginFolder, server: PluginFolderServer) {
  return folder.servers.length === 1 ? folder.display_name : server.name;
}

/** "list_jobs" reads "list jobs". Tools that would read alike keep their IDs. */
export function toolWords(ids: readonly string[]): string[] {
  const words = ids.map(
    (id) =>
      id
        .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
        .split(/[\s_.-]+/)
        .filter(Boolean)
        .join(" ")
        .toLowerCase() || id,
  );
  return words.map((text, index) =>
    words.indexOf(text) === words.lastIndexOf(text) ? text : ids[index]!,
  );
}

export function capitalize(text: string) {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/**
 * What a ticket source calls its items. `place` is the container ("Board"),
 * never the noun, so a source without names says "issues".
 */
export function itemNames(tickets?: { items?: ItemName | undefined } | null) {
  return tickets?.items ?? { one: "issue", many: "issues" };
}

/** A ticket source as a title or chip: "Print jobs", or "Issues". */
export function sourceTitle(tickets: Parameters<typeof itemNames>[0]) {
  return capitalize(itemNames(tickets).many);
}

/** Every declared tool, as what an agent just does and what it asks for first. */
export function toolGroups(tools: Tools) {
  const ids = Object.keys(tools);
  const words = toolWords(ids);
  // A tool with no kind counts as a change, so it asks too.
  const reads = (_: string, index: number) =>
    tools[ids[index]!]!.kind === "read";
  return {
    reads: words.filter(reads),
    asks: words.filter((word, index) => !reads(word, index)),
  };
}

const VERB =
  /^(add|browse|change|check|create|edit|find|list|look|make|manage|open|preview|read|search|see|send|update|view|write)\b(?!-)/i;

/** What a connector's row on the plugin page says about it. */
export function connectorSummary(
  folder: PluginFolder,
  server: PluginFolderServer,
) {
  const about = folder.servers.length === 1 && folder.description;
  if (about) {
    const text = about.replace(/\.$/, "");
    return VERB.test(text)
      ? `Connector. Agents can ${text.charAt(0).toLowerCase()}${text.slice(1)}.`
      : `Connector. ${text}.`;
  }
  const tools = toolWords(Object.keys(server.tools));
  return tools.length > 0
    ? `Connector. Tools: ${tools.join(", ")}.`
    : "Connector. It brings its own list of tools.";
}

export type LeftOut = {
  icon: DesktopIconName;
  name: string;
  /** The name is a file, a link or a field, so it reads as code. */
  code?: boolean;
  kind?: string;
  reason?: string;
};

const ESCAPED = String.raw`"((?:[^"\\]|\\.)*)"`;
const LEFT_OUT = new RegExp(
  `^Skipped (?:(skill|link|server|tickets for|logo|item name for) )?${ESCAPED}\\. (.+)$`,
);
const UNKNOWN_FIELD = new RegExp(
  `^plugin\\.json ignores the unknown field ${ESCAPED}\\.$`,
);

/** The core quotes a name the way Rust prints it: `\"` and `\\` are escaped. */
function plain(quoted: string) {
  return quoted.replace(/\\(["\\'])/g, "$1");
}

/** One warning from reading a plugin, as a row. Unknown wording stays whole. */
export function leftOut(warning: string): LeftOut {
  const field = UNKNOWN_FIELD.exec(warning);
  if (field)
    return {
      icon: "Ban",
      name: plain(field[1]!),
      code: true,
      kind: "Setting",
      reason: "ticketd doesn’t know this field in plugin.json",
    };
  const skipped = LEFT_OUT.exec(warning);
  if (!skipped) return { icon: "Ban", name: warning };
  const [, kind, quoted, why] = skipped;
  const name = plain(quoted!);
  const reason = capitalize(why!.replace(/\.$/, ""));
  const unused = why === "ticketd does not use it.";
  switch (kind) {
    case "skill":
      return {
        icon: "BookOpen",
        name,
        kind: "Skill",
        reason: "ticketd doesn’t use skills from a plugin",
      };
    case "link":
      return {
        icon: "Link",
        name,
        code: true,
        kind: "Link",
        reason: /leads (outside|to a parent)/i.test(why!)
          ? "It leads out of the folder"
          : reason,
      };
    case "server":
      return { icon: "Plug", name, code: true, kind: "Connector", reason };
    case "tickets for":
      return {
        icon: "CircleDot",
        name,
        code: true,
        kind: "Ticket source",
        reason,
      };
    case "logo":
      return { icon: "Image", name, code: true, kind: "Logo", reason };
    case "item name for":
      return { icon: "Tag", name, code: true, kind: "Item name", reason };
  }
  if (unused && name === "skills")
    return {
      icon: "BookOpen",
      name: "Skills",
      kind: "Skill",
      reason: "ticketd doesn’t use skills from a plugin",
    };
  if (unused && name === "hooks.json")
    return {
      icon: "FileText",
      name: "Hooks",
      kind: "Hook",
      reason: "ticketd doesn’t use hooks from a plugin",
    };
  return {
    icon: "FileText",
    name,
    code: true,
    reason: unused
      ? "ticketd doesn’t use it"
      : why === "Use regular files and folders."
        ? "ticketd only uses regular files and folders"
        : reason,
  };
}

/** What the person agrees to before any of these programs can start. */
export function programWarning(
  programs: readonly PluginProgram[],
  {
    services = programs.length,
    usesKey = false,
  }: { services?: number; usesKey?: boolean } = {},
) {
  const many = programs.length > 1;
  const opening = many
    ? `${services > programs.length ? `${programs.length} of its` : `Its ${programs.length}`} connectors are programs. They run`
    : services > 1
      ? "One of its connectors is a program. It runs"
      : "This is a program. It runs";
  const key = usesKey
    ? `An agent that runs commands could read ${many ? "their keys" : "its key"}.`
    : `If ${many ? "one uses" : "it uses"} a key, an agent that runs commands could read it.`;
  const downloads = programs.filter((program) => program.downloads_code);
  const certain = downloads.every((program) => downloadSource(program));
  const code = many
    ? `A command ${certain ? "downloads" : "may download"} code`
    : `Its command ${certain ? "downloads the" : "may download"} code`;
  return [
    `${opening} on this computer as you, with access to your files and the network.`,
    key,
    downloads.length > 0 && `${code}, so ticketd can’t show you what will run.`,
  ]
    .filter(Boolean)
    .join(" ");
}

/** Package managers' commands that fetch a package to run it. */
const REMOTE: Record<string, string[] | undefined> = {
  npm: ["exec", "x"],
  pnpm: ["dlx"],
  yarn: ["dlx"],
};
const NPM = /^(@[\w.-]+\/)?[\w.-]+(@[\w.^~*-]+)?$/;
const PYPI = /^[\w.-]+(\[[\w,.-]+\])?((@|==)[\w.*-]+)?$/;

/**
 * The registry a launcher such as `npx` reads its package from. Null when the
 * command names a URL, a path or another registry, or isn't a known launcher.
 */
export function downloadSource(program: PluginProgram): "npm" | "PyPI" | null {
  const launcher = program.command
    .split(/[\\/]/)
    .at(-1)!
    .toLowerCase()
    .replace(/\.(cmd|exe)$/, "");
  const args = program.args.filter(
    (arg) => !["-y", "--yes", "-q", "--quiet"].includes(arg),
  );
  const [first = "", second = ""] = args;
  const starts = (spec: string, form: RegExp) =>
    form.test(spec) && !spec.startsWith("-") && !spec.startsWith(".");
  if (launcher === "npx" || launcher === "bunx")
    return starts(first, NPM) ? "npm" : null;
  if (REMOTE[launcher]?.includes(first))
    return starts(second, NPM) ? "npm" : null;
  if (launcher === "uvx") return starts(first, PYPI) ? "PyPI" : null;
  return null;
}

/** "https://mcp.harbor.example/" adds nothing to "mcp.harbor.example". */
export function destinations(server: PluginFolderServer): string[] {
  const { address, hosts } = server;
  if (!address) return hosts;
  const url = URL.canParse(address) ? new URL(address) : null;
  if (!url) return [address, ...hosts];
  const rest = hosts.filter((host) => host !== url.hostname);
  return url.href === `https://${url.hostname}/`
    ? [url.hostname, ...rest]
    : [address, ...rest];
}
