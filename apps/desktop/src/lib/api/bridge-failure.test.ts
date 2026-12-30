import { describe, expect, it } from "vitest";
import {
  BridgeFailure,
  chatFailureCodes,
  failureCodes,
  toFailure,
} from "./bridge-failure";

describe("bridge-failure", () => {
  it("recognizes extension_crash_limit and extension_timeout_limit without falling back to failed", () => {
    const crash = toFailure({
      code: "extension_crash_limit",
      message: "raw crash details",
    });
    expect(crash.code).toBe("extension_crash_limit");
    expect(crash.kind).toBe("extension_crash_limit");
    expect(crash.message).toBe("raw crash details");

    const timeout = toFailure({
      code: "extension_timeout_limit",
      message: "raw timeout details",
    });
    expect(timeout.code).toBe("extension_timeout_limit");
    expect(timeout.kind).toBe("extension_timeout_limit");
    expect(timeout.message).toBe("raw timeout details");

    const unknown = toFailure({
      code: "some_unknown_future_code",
      message: "raw unknown details",
    });
    expect(unknown.code).toBe("unrecognized");
  });

  it("maps every declared failure code and chat failure code accurately", () => {
    for (const code of failureCodes) {
      const failure = toFailure({ code, message: `msg:${code}` });
      expect(failure.code).toBe(code);
      expect(failure.message).toBe(`msg:${code}`);
      expect(failure.index).toBeNull();
      expect(failure.fields).toEqual([]);
      expect(failure.causeCode).toBeNull();
      expect(failure.safetyBackup).toBeUndefined();
    }
    for (const code of chatFailureCodes) {
      const failure = toFailure({ code, message: `chat:${code}` });
      expect(failure.code).toBe(
        (failureCodes as readonly string[]).includes(code) ? code : "failed",
      );
    }
  });

  it("parses optional batch, fields, cause, and safety_backup fields", () => {
    const existing = new BridgeFailure("conflict", "already parsed");
    expect(toFailure(existing)).toBe(existing);

    const batch = toFailure({
      code: "batch_operation",
      message: "batch failed",
      index: 3,
      cause: "stale",
      safety_backup: "/tmp/backup.zip",
      fields: [
        { field: "token", message: "required" },
        { field: null, message: "form error" },
        { message: "bare error" },
      ],
    });
    expect(batch.code).toBe("batch_operation");
    expect(batch.kind).toBe("failed");
    expect(batch.index).toBe(3);
    expect(batch.causeCode).toBe("failed");
    expect(batch.safetyBackup).toBe("/tmp/backup.zip");
    expect(batch.fields).toEqual([
      { field: "token", message: "required" },
      { field: null, message: "form error" },
      { message: "bare error" },
    ]);

    const badCause = toFailure({
      code: "batch_operation",
      message: "bad cause",
      cause: 42,
    });
    expect(badCause.code).toBe("batch_operation");
    expect(badCause.causeCode).toBeNull();

    const unknownCause = toFailure({
      code: "batch_operation",
      message: "future cause",
      cause: "future_error",
    });
    expect(unknownCause.causeCode).toBe("unrecognized");
  });

  it("falls back to failed for non-objects, missing required fields, or wrong field types", () => {
    for (const bad of [
      null,
      undefined,
      "plain string",
      42,
      {},
      { code: "not_found" },
      { message: "missing code" },
      { code: 123, message: "bad code" },
      { code: "not_found", message: "bad index", index: "1" },
      { code: "not_found", message: "bad backup", safety_backup: 99 },
      { code: "not_found", message: "bad fields", fields: "nope" },
      { code: "not_found", message: "bad field item", fields: [null] },
      {
        code: "not_found",
        message: "bad field msg",
        fields: [{ field: "x", message: 1 }],
      },
      {
        code: "not_found",
        message: "bad field name",
        fields: [{ field: 1, message: "ok" }],
      },
    ]) {
      const failure = toFailure(bad);
      expect(failure.code).toBe("failed");
    }
    const err = toFailure(new Error("boom"));
    expect(err.code).toBe("failed");
    expect(err.message).toBe("boom");
  });
});
