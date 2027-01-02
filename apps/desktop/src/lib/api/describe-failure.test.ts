import { describe, expect, it } from "vitest";
import { BridgeFailure } from "./bridge-failure";
import { describeFailure, sentence } from "./describe-failure";

describe("describeFailure", () => {
  it("offers Retry when the source extension has crashed repeatedly", () => {
    expect(
      describeFailure(
        { code: "extension_crash_limit", message: "runtime details" },
        "sync this connection",
      ),
    ).toMatchObject({
      code: "extension_crash_limit",
      action: "retry",
      sentence: "The source extension stopped after repeated crashes.",
      details: "runtime details",
    });
  });

  it("offers Retry when the source extension has timed out repeatedly", () => {
    expect(
      describeFailure(
        { code: "extension_timeout_limit", message: "timeout details" },
        "sync this connection",
      ),
    ).toMatchObject({
      code: "extension_timeout_limit",
      action: "retry",
      sentence: "The source extension stopped after repeated timeouts.",
      details: "timeout details",
    });
  });

  it("says what did not happen in plain words and keeps the raw text for Details", () => {
    const failure = describeFailure(
      {
        code: "workspace_read_only",
        message:
          "workspace database error: attempt to write a readonly database",
      },
      "archive Docs launch",
    );
    expect(failure).toEqual({
      code: "workspace_read_only",
      title: "Couldn't archive Docs launch",
      sentence: "The workspace is read-only, so nothing changed.",
      action: "retry",
      details: "workspace database error: attempt to write a readonly database",
    });
  });

  it("says a Chat is changing hands when planning is asked for in it", () => {
    const failure = describeFailure(
      {
        code: "chat_handover_pending",
        message:
          "A handoff is waiting in this Chat. Finish or cancel it first.",
      },
      "send your message",
    );
    expect(failure).toMatchObject({
      code: "chat_handover_pending",
      sentence: "A handoff is waiting in this Chat. Finish or cancel it first.",
      action: null,
    });
  });

  it("describes a rejected batch operation by its cause", () => {
    const failure = describeFailure(
      new BridgeFailure("batch_operation", "raw", 2, [], "disk_full"),
      "move 3 tickets",
    );
    expect(failure.code).toBe("disk_full");
    expect(failure.sentence).toBe("The disk is full, so nothing changed.");
  });

  it.each([
    { code: "new_failure" },
    { code: "batch_operation", cause: "new_failure", index: 0 },
  ])("offers no retry for an unrecognized wire failure ($code)", (failure) => {
    expect(
      describeFailure(
        { ...failure, message: "diagnostics" },
        "save the update",
        {
          readable: true,
        },
      ),
    ).toMatchObject({
      title: "Couldn't save the update",
      sentence:
        "The result couldn't be confirmed. Check the saved state before trying again.",
      action: null,
      details: "diagnostics",
    });
  });

  it("offers no Retry for a file that is too large, and no button for a limit that cannot be changed", () => {
    expect(
      describeFailure({ code: "too_large", message: "x" }, "attach report.pdf")
        .action,
    ).toBeNull();
  });

  it("names a damaged upload by its ID, says its files were kept, and offers Retry after repair", () => {
    const id = "6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f";
    const described = describeFailure(
      {
        code: "damaged_upload",
        message: `attachment: damaged upload ${id} (its recovery record is not valid: x). Its files were kept`,
      },
      "load files",
    );
    expect(described.sentence).toBe(
      `A damaged upload (ID ${id}) stopped this. Its files were kept; repair or remove its folder in the Workspace's attachments folder, then try again.`,
    );
    expect(described.action).toBe("retry");
    expect(described.details).toContain(id);
  });

  it("describes workspace_locked with Retry and preserves raw lock details", () => {
    expect(
      describeFailure(
        {
          code: "workspace_locked",
          message:
            "another ticketd upload or process is holding the attachment upload lock",
        },
        "back up your workspace",
      ),
    ).toEqual({
      code: "workspace_locked",
      title: "Couldn't back up your workspace",
      sentence:
        "Another ticketd operation is using the workspace. Nothing changed.",
      action: "retry",
      details:
        "another ticketd upload or process is holding the attachment upload lock",
    });
  });
});

describe("a message written for people", () => {
  const refusal = {
    code: "failed",
    message:
      "sync storage: storage: the bucket b does not exist; check the name",
  };

  it("stays out of the headline unless the caller knows the text is its own", () => {
    expect(describeFailure(refusal, "read the bucket").sentence).toBe(
      "The result couldn't be confirmed. Check the saved state before trying again.",
    );
  });

  it("is the sentence when the caller says so, with the raw text kept for Details", () => {
    const failure = describeFailure(refusal, "read the bucket", {
      readable: true,
    });
    expect(failure.sentence).toBe(
      "The bucket b does not exist; check the name.",
    );
    expect(failure.details).toBe(refusal.message);
  });

  it("is also the sentence of a not found failure the caller words itself, and offers another", () => {
    const failure = describeFailure(
      { code: "not_found", message: "sync storage: the bucket b is missing" },
      "read the bucket",
      { readable: true },
    );
    expect(failure.sentence).toBe("The bucket b is missing.");
    expect(failure.action).toBe("choose_another");
    expect(
      describeFailure({ code: "not_found", message: "x" }, "read the bucket")
        .sentence,
    ).toBe("It was deleted or moved.");
  });

  it("never replaces what a classified failure already says", () => {
    expect(
      describeFailure({ code: "offline", message: "dns" }, "read the bucket", {
        readable: true,
      }).sentence,
    ).toBe("ticketd can't reach the service. Check the connection.");
  });
});

describe("sentence", () => {
  it("drops internal prefixes and CLI commands and ends with a period", () => {
    expect(
      sentence(
        "Error: document 'D-1' is in trash; restore it with `ticketd document restore D-1` first",
      ),
    ).toBe("Document 'D-1' is in trash; restore it first.");
    expect(sentence("  the Claude bridge stopped during hello ")).toBe(
      "The Claude bridge stopped during hello.",
    );
  });

  it("tells a sign-in that never finished from one that cannot start, and neither as unconfirmed", () => {
    const unconfigured = describeFailure(
      { code: "drive_unconfigured", message: "no configuration" },
      "connect Google Drive",
    );
    expect(unconfigured.sentence).toContain(
      "no Google Drive app configuration",
    );
    expect(unconfigured.action).toBeNull();
    const cancelled = describeFailure(
      { code: "sign_in_cancelled", message: "timed out" },
      "connect Google Drive",
    );
    expect(cancelled.sentence).not.toContain("confirmed");
    expect(cancelled.action).toBe("retry");
  });

  it("mentions the safety backup for installed_workspace_unavailable only when present", () => {
    const withBackup = describeFailure(
      {
        code: "installed_workspace_unavailable",
        safety_backup: "/tmp/safety.sqlite3",
        message: "open failed",
      },
      "replace the Workspace",
    );
    expect(withBackup.sentence).toBe(
      "This Workspace was replaced. Its safety backup is available.",
    );
    expect(withBackup.safetyBackup).toBe("/tmp/safety.sqlite3");

    const withoutBackup = describeFailure(
      {
        code: "installed_workspace_unavailable",
        message: "open failed",
      },
      "replace the Workspace",
    );
    expect(withoutBackup.sentence).toBe("This Workspace was replaced.");
    expect(withoutBackup.safetyBackup).toBeUndefined();
  });
});
