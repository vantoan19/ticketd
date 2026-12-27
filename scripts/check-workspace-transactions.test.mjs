import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const sourceRoot = fileURLToPath(
  new URL("../crates/ticketd-core/src/", import.meta.url),
);
const transactionOwners = new Set([
  "read_scope.rs",
  "write_scope.rs",
  // Schema upgrades, backup barriers, archive staging and backup inspection.
  "format.rs",
  "backup.rs",
  "backup_archive.rs",
  "backup_review.rs",
  // Separate SQLite files with independent transactions and lock policies.
  "chats/journal.rs",
  "pull_requests/cache.rs",
]);

const transactionOpeners =
  /(?:\.|\bConnection\s*::)\s*(?:transaction(?:_with_behavior)?|unchecked_transaction|savepoint(?:_with_name)?)\s*\(|\b(?:Transaction|Savepoint)\s*::\s*new(?:_unchecked|_with_name)?\s*\(|"\s*(?:BEGIN(?:\s+(?:DEFERRED|IMMEDIATE|EXCLUSIVE|TRANSACTION))*\s*(?=[";#])|SAVEPOINT\b)/gi;

function* rustFiles(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory() && entry.name !== "tests") {
      yield* rustFiles(path);
    } else if (
      entry.isFile() &&
      entry.name.endsWith(".rs") &&
      !/(?:^|_)tests\.rs$/.test(entry.name)
    ) {
      yield path;
    }
  }
}

test("live Workspace transaction openers belong to the read and write scopes", () => {
  const violations = [];
  for (const path of rustFiles(sourceRoot)) {
    const file = relative(sourceRoot, path).split(sep).join("/");
    if (transactionOwners.has(file)) continue;
    const source = readFileSync(path, "utf8").replace(
      /^[ \t]*\/\/[^\n]*/gm,
      "",
    );
    for (const match of source.matchAll(transactionOpeners)) {
      const line = source.slice(0, match.index).split("\n").length;
      violations.push(`${file}:${line}: ${match[0].trim()}`);
    }
  }
  assert.deepEqual(violations, []);
});
