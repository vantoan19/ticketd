import { log } from "node:console";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { URL, fileURLToPath } from "node:url";
import { approved, recommendations, sourcePath } from "./find.ts";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    affected: { type: "boolean" },
    check: { type: "string", multiple: true },
    exception: { type: "string", multiple: true },
  },
});
const root = fileURLToPath(new URL("../../", import.meta.url));
const entries = Object.values(
  JSON.parse(
    readFileSync(
      new URL("../../target/catalog-index.json", import.meta.url),
      "utf8",
    ),
  ).entries,
);
if (values.affected) {
  if (!positionals.length)
    throw new Error("Pass the changed files after --affected.");
  const { affected } = await import("./review.ts");
  const stories = entries
    .filter(
      (entry) => entry.type === "story" && !entry.tags.includes("removed"),
    )
    .map((entry) => ({
      id: entry.id,
      title: entry.title,
      name: entry.name,
      status: approved(entry) ? "canonical" : "review only",
      story: sourcePath(entry.importPath),
      url: "http://127.0.0.1:6006/?path=/story/" + entry.id,
    }));
  const git = (...args) =>
    execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
  const report = {
    revision: git("rev-parse", "HEAD"),
    dirty: !!git("status", "--porcelain", "--", "apps"),
    checks: values.check ?? [],
    exceptions: values.exception ?? [],
    changes: affected(root, positionals, stories),
  };
  const json = JSON.stringify(report, null, 2);
  writeFileSync(
    new URL("../../target/catalog-review.json", import.meta.url),
    json + "\n",
  );
  log(json);
} else {
  if (values.check || values.exception)
    throw new Error("Use --affected to record checks and exceptions.");
  const { catalogAudit } = await import("./audit-catalog.mjs");
  log(
    JSON.stringify(
      recommendations(
        entries,
        positionals.join(" "),
        catalogAudit(entries).rows,
      ),
      null,
      2,
    ),
  );
}
