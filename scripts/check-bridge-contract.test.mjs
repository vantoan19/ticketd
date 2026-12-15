import assert from "node:assert/strict";
import test from "node:test";
import { commandNames, compareNames } from "./check-bridge-contract.mjs";

test("Tauri registrations have one owner per invoke name", () => {
  const dispatch = [
    "command_dispatch.rs",
    "const COMMAND_FAMILIES: &[CommandFamily] = &[a::COMMAND_FAMILY, b::COMMAND_FAMILY];",
  ];
  assert.deepEqual(
    commandNames([
      dispatch,
      ["a.rs", "command_family![update: blocking];"],
      ["b.rs", "command_family![read];"],
    ]),
    ["read", "update"],
  );
  assert.throws(
    () =>
      commandNames([
        dispatch,
        ["a.rs", "command_family![update: blocking];"],
        ["b.rs", "command_family![update];"],
      ]),
    /Duplicate Tauri command update/,
  );
  assert.throws(
    () =>
      commandNames([
        dispatch,
        ["a.rs", "command_family![update];"],
        ["b.rs", "command_family![read];"],
        ["forgotten.rs", "command_family![forgotten];"],
      ]),
    /Unregistered command family forgotten/,
  );
  assert.throws(
    () => commandNames([dispatch, ["a.rs", "command_family![update];"]]),
    /Missing command family b/,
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

test("duplicate client failure codes fail while Rust producers can share a code", () => {
  for (const title of ["Desktop failure codes", "Chat failure codes"]) {
    compareNames(title, ["shared", "shared"], ["shared"]);
    assert.throws(
      () => compareNames(title, ["shared"], ["shared", "shared"]),
      /Duplicate entries in TypeScript: shared/,
    );
  }
});
