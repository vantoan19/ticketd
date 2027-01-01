import { expect, test } from "vitest";
import type {
  PluginFolder,
  PluginFolderServer,
  PluginProgram,
} from "@/lib/api/plugin-folders";
import {
  connectorSummary,
  destinations,
  downloadSource,
  itemNames,
  leftOut,
  programWarning,
  sourceTitle,
  toolGroups,
} from "./plugin-folder-words";

const server: PluginFolderServer = {
  name: "print",
  type: "stdio",
  hosts: [],
  address: null,
  sign_in: [],
  sign_in_fields: [],
  tools: {},
  tickets: null,
  program: null,
};
const folder: PluginFolder = {
  name: "print-shop",
  display_name: "Print Shop",
  publisher: null,
  version: null,
  servers: [server],
  warnings: [],
};
const runs = (
  command: string,
  args: string[] = [],
  downloads_code = true,
): PluginProgram => ({ command, args, cwd: null, downloads_code });

test("every declared tool is shown, and one without a kind asks first", () => {
  expect(
    toolGroups({
      list_jobs: { kind: "read" },
      "cancel-job": { kind: "change" },
      mysteryTool: {},
      "print.now": { kind: "change" },
      print_now: { kind: "change" },
    }),
  ).toEqual({
    reads: ["list jobs"],
    asks: ["cancel job", "mystery tool", "print.now", "print_now"],
  });
});

test("the plugin's own description says what agents can do when it names an action", () => {
  const says = (description: string) =>
    connectorSummary({ ...folder, description }, server);
  expect(says("See and change print jobs.")).toBe(
    "Connector. Agents can see and change print jobs.",
  );
  expect(says("Print jobs for the shop floor")).toBe(
    "Connector. Print jobs for the shop floor.",
  );
  expect(connectorSummary(folder, server)).toBe(
    "Connector. It brings its own list of tools.",
  );
});

test("a warning becomes a row, and an unknown one keeps all its words", () => {
  expect(
    leftOut('Skipped skill "Follow-up \\"mail\\"". ticketd does not use it.'),
  ).toMatchObject({ name: 'Follow-up "mail"', kind: "Skill" });
  expect(
    leftOut('Skipped server "old". Use stdio or streamable-http.'),
  ).toMatchObject({
    name: "old",
    kind: "Connector",
    reason: "Use stdio or streamable-http",
  });
  expect(leftOut("Something new happened.")).toEqual({
    icon: "Ban",
    name: "Something new happened.",
  });
});

test("a logo and an item name that were left out become rows", () => {
  expect(
    leftOut('Skipped logo "assets/logo.svg". The file is missing.'),
  ).toEqual({
    icon: "Image",
    name: "assets/logo.svg",
    code: true,
    kind: "Logo",
    reason: "The file is missing",
  });
  expect(
    leftOut(
      'Skipped item name for "print-queue". Use at most 40 characters for items.many.',
    ),
  ).toMatchObject({
    name: "print-queue",
    kind: "Item name",
    reason: "Use at most 40 characters for items.many",
  });
});

test("a ticket source says its own items, and issues without them", () => {
  const items = { one: "print job", many: "print jobs" };
  expect(itemNames({ items })).toEqual(items);
  expect(itemNames({})).toEqual({ one: "issue", many: "issues" });
  expect(itemNames(null)).toEqual({ one: "issue", many: "issues" });
  expect(sourceTitle({ items })).toBe("Print jobs");
  // Only the first letter changes.
  expect(sourceTitle({ items: { one: "NFC tag", many: "NFC tags" } })).toBe(
    "NFC tags",
  );
  expect(sourceTitle(undefined)).toBe("Issues");
});

test("the warning claims a download or a key only when the plugin says so", () => {
  const local = programWarning([runs("node", ["index.js"], false)]);
  expect(local).toMatch(/^This is a program\. It runs on this computer as you/);
  expect(local).toContain("If it uses a key");
  expect(local).not.toContain("download");
  expect(
    programWarning([runs("npx", ["-y", "postbox-mcp@0.9.0"])], {
      usesKey: true,
    }),
  ).toMatch(/could read its key\. Its command downloads the code/);
  expect(programWarning([runs("sh", ["start.sh"])])).toContain(
    "may download code",
  );
  expect(
    programWarning([runs("node"), runs("npx", ["mail"])], { services: 3 }),
  ).toMatch(/^2 of its connectors are programs\. They run/);
});

test("a download names its registry only when the command fetches a package from it", () => {
  expect(downloadSource(runs("npx", ["-y", "@harbor/mail@2"]))).toBe("npm");
  expect(downloadSource(runs("npm", ["exec", "mail"]))).toBe("npm");
  expect(downloadSource(runs("uvx", ["harbor-mail==1.0"]))).toBe("PyPI");
  for (const args of [
    ["https://harbor.example/mail.tgz"],
    ["./mail"],
    ["--registry=https://npm.harbor.example", "mail"],
  ])
    expect(downloadSource(runs("npx", args))).toBeNull();
  expect(downloadSource(runs("sh", ["mail"]))).toBeNull();
});

test("a hosted server keeps its full address unless the path is empty", () => {
  const at = (address: string) =>
    destinations({ ...server, address, hosts: ["mcp.harbor.example"] });
  expect(at("https://mcp.harbor.example/")).toEqual(["mcp.harbor.example"]);
  expect(at("https://mcp.harbor.example/team")).toEqual([
    "https://mcp.harbor.example/team",
  ]);
});
