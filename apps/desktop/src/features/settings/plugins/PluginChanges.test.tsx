// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { PluginFolder, PluginLogos } from "@/lib/api/plugin-folders";
import { PluginFolderReview } from "./PluginFolderContents";
import type { PluginChangeSet } from "./PluginChanges";

afterEach(cleanup);

const mark = (name: string) => ({
  light: `data:image/svg+xml;base64,${btoa(name)}`,
  dark: null,
});
const folder: PluginFolder = {
  name: "print-shop",
  display_name: "Print Shop",
  version: "1.3.0",
  publisher: "Mori Print Studio",
  warnings: [],
  servers: [
    {
      name: "queue",
      type: "streamable-http",
      hosts: ["print.example"],
      address: "https://print.example/mcp",
      sign_in: [],
      sign_in_fields: [],
      tools: {},
      tickets: {
        id: "print-jobs",
        place: "Queue",
        items: { one: "print job", many: "print jobs" },
      },
      program: null,
    },
  ],
};
const server = {
  name: "queue",
  new_tools: [],
  changed_tools: [],
  removed_tools: [],
  added_hosts: [],
  removed_hosts: [],
  command: null,
};
const changes = (
  from: Partial<PluginChangeSet> & { server?: object },
): PluginChangeSet => ({
  changed_files: 0,
  servers: [{ ...server, ...from.server }],
  ...from,
});

function review(set: PluginChangeSet, logos: PluginLogos | undefined) {
  render(<PluginFolderReview folder={folder} changes={set} logos={logos} />);
  return screen.getByRole("list");
}

test("a new logo shows its mark for the plugin and for its connector", () => {
  const logos = {
    plugin: mark("plugin"),
    servers: { queue: mark("queue") },
  };
  const rows = within(
    review(
      changes({ logo_changed: true, server: { logo_changed: true } }),
      logos,
    ),
  );
  const logoRows = rows.getAllByText("Logo").map((name) => name.closest("li")!);
  expect(logoRows).toHaveLength(2);
  expect(logoRows.map((row) => within(row).getByText("New logo"))).toHaveLength(
    2,
  );
  expect(
    logoRows.map((row) => row.querySelector("image")?.getAttribute("href")),
  ).toEqual([logos.plugin.light, logos.servers.queue.light]);
  expect(within(logoRows[0]!).getByText("Plugin")).toBeTruthy();
  expect(within(logoRows[1]!).getByText("Connector")).toBeTruthy();
});

test("a logo taken away says so and keeps the icon", () => {
  const rows = within(
    review(changes({ logo_changed: true }), { plugin: null, servers: {} }),
  );
  const row = rows.getByText("Logo").closest("li")!;
  expect(within(row).getByText("Logo removed")).toBeTruthy();
  expect(within(row).queryByText("New logo")).toBeNull();
  expect(row.querySelector("image")).toBeNull();
});

test("a changed item name shows what the source now brings in and what it did", () => {
  const rows = within(
    review(
      changes({
        server: {
          items: {
            before: { one: "job", many: "jobs" },
            after: { one: "print job", many: "print jobs" },
          },
        },
      }),
      undefined,
    ),
  );
  const row = rows.getByText("Print jobs").closest("li")!;
  expect(within(row).getByText("Ticket source")).toBeTruthy();
  expect(within(row).getByText("Now brings in print jobs")).toBeTruthy();
  expect(within(row).getByText("It was jobs")).toBeTruthy();
});

test("a source that had no item name was bringing in issues", () => {
  const rows = within(
    review(
      changes({
        server: {
          items: {
            before: null,
            after: { one: "print job", many: "print jobs" },
          },
        },
      }),
      undefined,
    ),
  );
  expect(rows.getByText("It was issues")).toBeTruthy();
});
