import assert from "node:assert/strict";
import test from "node:test";
import { commandNames, compareNames } from "./check-bridge-contract.mjs";

test("Tauri registrations have one owner per invoke name", () => {
  assert.deepEqual(commandNames(["generate_handler![a::update, read]"]), [
    "read",
    "update",
  ]);
  assert.throws(
    () =>
      commandNames([
        "generate_handler![a::update]",
        "generate_handler![b::update]",
      ]),
    /Duplicate Tauri command update/,
  );
});

test("a one-sided command or failure code fails the contract comparison", () => {
  for (const title of ["Desktop commands", "Desktop failure codes"]) {
    compareNames(title, ["shared"], ["shared"]);
    assert.throws(
      () => compareNames(title, ["shared", "added"], ["shared"]),
      /Missing from TypeScript: added/,
    );
    assert.throws(
      () => compareNames(title, ["shared"], ["shared", "retired"]),
      /Missing from Rust: retired/,
    );
  }
});
