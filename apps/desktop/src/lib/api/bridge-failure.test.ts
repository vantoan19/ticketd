import { describe, expect, it } from "vitest";
import { toFailure } from "./bridge-failure";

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
});
