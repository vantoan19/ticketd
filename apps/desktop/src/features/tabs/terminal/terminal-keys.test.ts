import { describe, expect, test } from "vitest";
import {
  classifyTerminalKey,
  isCloseTabShortcut,
  isNewTerminalShortcut,
  isOpenTerminalShortcut,
  tabSwitchShortcutIndex,
  type TerminalKeyEventLike,
} from "@/features/tabs/terminal/terminal-keys";

function keyEvent(
  overrides: Partial<TerminalKeyEventLike> & { key: string },
): TerminalKeyEventLike {
  return {
    code: overrides.code ?? "",
    metaKey: false,
    ctrlKey: false,
    shiftKey: false,
    altKey: false,
    ...overrides,
  };
}

describe("classifyTerminalKey", () => {
  test("routes reserved app shortcuts on macOS", () => {
    expect(
      classifyTerminalKey(keyEvent({ key: "k", metaKey: true }), true),
    ).toBe("app");
    expect(
      classifyTerminalKey(keyEvent({ key: "w", metaKey: true }), true),
    ).toBe("app");
    expect(
      classifyTerminalKey(keyEvent({ key: "t", metaKey: true }), true),
    ).toBe("app");
    expect(
      classifyTerminalKey(
        keyEvent({ key: "`", code: "Backquote", ctrlKey: true }),
        true,
      ),
    ).toBe("app");
    for (let digit = 1; digit <= 9; digit += 1) {
      expect(
        classifyTerminalKey(
          keyEvent({
            key: String(digit),
            code: `Digit${digit}`,
            metaKey: true,
          }),
          true,
        ),
      ).toBe("app");
    }
  });

  test("routes reserved app shortcuts on Windows and Linux", () => {
    expect(
      classifyTerminalKey(keyEvent({ key: "k", ctrlKey: true }), false),
    ).toBe("app");
    expect(
      classifyTerminalKey(keyEvent({ key: "w", ctrlKey: true }), false),
    ).toBe("app");
    expect(
      classifyTerminalKey(keyEvent({ key: "t", ctrlKey: true }), false),
    ).toBe("app");
    expect(
      classifyTerminalKey(
        keyEvent({ key: "`", code: "Backquote", ctrlKey: true }),
        false,
      ),
    ).toBe("app");
    for (let digit = 1; digit <= 9; digit += 1) {
      expect(
        classifyTerminalKey(
          keyEvent({
            key: String(digit),
            code: `Digit${digit}`,
            ctrlKey: true,
          }),
          false,
        ),
      ).toBe("app");
    }
  });

  test("distinguishes platform copy/paste from shell Ctrl+C and Ctrl+V", () => {
    // macOS: Cmd+C / Cmd+V are copy/paste; Ctrl+C / Ctrl+V go to the shell
    expect(
      classifyTerminalKey(keyEvent({ key: "c", metaKey: true }), true),
    ).toBe("copy");
    expect(
      classifyTerminalKey(keyEvent({ key: "v", metaKey: true }), true),
    ).toBe("paste");
    expect(
      classifyTerminalKey(keyEvent({ key: "c", ctrlKey: true }), true),
    ).toBe("terminal");
    expect(
      classifyTerminalKey(keyEvent({ key: "v", ctrlKey: true }), true),
    ).toBe("terminal");

    // Windows/Linux: Ctrl+Shift+C / Ctrl+Shift+V are copy/paste; Ctrl+C / Ctrl+V go to the shell
    expect(
      classifyTerminalKey(
        keyEvent({ key: "C", ctrlKey: true, shiftKey: true }),
        false,
      ),
    ).toBe("copy");
    expect(
      classifyTerminalKey(
        keyEvent({ key: "V", ctrlKey: true, shiftKey: true }),
        false,
      ),
    ).toBe("paste");
    expect(
      classifyTerminalKey(keyEvent({ key: "c", ctrlKey: true }), false),
    ).toBe("terminal");
    expect(
      classifyTerminalKey(keyEvent({ key: "v", ctrlKey: true }), false),
    ).toBe("terminal");
  });

  test("passes every other shell control and typing key to the terminal", () => {
    // macOS Ctrl+W / Ctrl+K / Ctrl+T stay shell editing keys (not Cmd)
    expect(
      classifyTerminalKey(keyEvent({ key: "w", ctrlKey: true }), true),
    ).toBe("terminal");
    expect(
      classifyTerminalKey(keyEvent({ key: "k", ctrlKey: true }), true),
    ).toBe("terminal");
    expect(
      classifyTerminalKey(keyEvent({ key: "t", ctrlKey: true }), true),
    ).toBe("terminal");

    for (const mac of [true, false]) {
      expect(
        classifyTerminalKey(keyEvent({ key: "d", ctrlKey: true }), mac),
      ).toBe("terminal");
      expect(
        classifyTerminalKey(keyEvent({ key: "z", ctrlKey: true }), mac),
      ).toBe("terminal");
      expect(
        classifyTerminalKey(keyEvent({ key: "r", ctrlKey: true }), mac),
      ).toBe("terminal");
      expect(classifyTerminalKey(keyEvent({ key: "Escape" }), mac)).toBe(
        "terminal",
      );
      expect(classifyTerminalKey(keyEvent({ key: "c" }), mac)).toBe("terminal");
      expect(classifyTerminalKey(keyEvent({ key: "Enter" }), mac)).toBe(
        "terminal",
      );
      expect(classifyTerminalKey(keyEvent({ key: "Tab" }), mac)).toBe(
        "terminal",
      );
    }
  });

  test("exposes accurate shortcut matchers for Tabs panel wiring", () => {
    expect(
      isOpenTerminalShortcut(
        keyEvent({ key: "`", code: "Backquote", ctrlKey: true }),
      ),
    ).toBe(true);
    expect(
      isOpenTerminalShortcut(
        keyEvent({ key: "`", code: "Backquote", metaKey: true }),
      ),
    ).toBe(false);
    expect(
      isNewTerminalShortcut(keyEvent({ key: "t", metaKey: true }), true),
    ).toBe(true);
    expect(
      isCloseTabShortcut(keyEvent({ key: "w", ctrlKey: true }), false),
    ).toBe(true);
    expect(
      tabSwitchShortcutIndex(
        keyEvent({ key: "3", code: "Digit3", metaKey: true }),
        true,
      ),
    ).toBe(2);
    expect(
      tabSwitchShortcutIndex(
        keyEvent({ key: "0", code: "Digit0", metaKey: true }),
        true,
      ),
    ).toBeNull();
  });
});
