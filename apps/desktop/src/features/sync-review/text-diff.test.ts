import { expect, test } from "vitest";
import { diffLines, diffWords, foldLines, type DiffLine } from "./text-diff";

const changed = (parts: { text: string; changed: boolean }[]) =>
  parts.filter((part) => part.changed).map((part) => part.text);

test("marks the words each side has that the other lacks", () => {
  const { before, after } = diffWords(
    "Limit logins per account only.",
    "Limit logins per account and IP address.",
  );
  expect(changed(before)).toEqual(["only."]);
  expect(changed(after)).toEqual(["and IP address."]);
  expect(before.map((part) => part.text).join("")).toBe(
    "Limit logins per account only.",
  );
});

test("identical text has nothing marked", () => {
  const { before, after } = diffWords("Same text", "Same text");
  expect(changed(before)).toEqual([]);
  expect(changed(after)).toEqual([]);
});

test("an added line in the middle is the only change", () => {
  const { before, after } = diffWords("a\nc", "a\nb\nc");
  expect(changed(before)).toEqual([]);
  expect(changed(after).join("").trim()).toBe("b");
});

test("a long run of blank lines survives beside a folded passage", () => {
  // More lines than can be passed to one Array.push call.
  const lines = foldLines(
    "A" + "\n".repeat(140_000) + "Local\nOne\nTwo\nThree",
    "A\nRemote\nOne\nTwo\nThree",
  );
  expect(lines).toHaveLength(140_002);
  expect(lines?.[139_999]).toEqual({ kind: "line", parts: [] });
  expect(lines?.[140_000]).toEqual({
    kind: "line",
    parts: [{ text: "Local", changed: true }],
  });
  expect(lines?.at(-1)).toEqual({ kind: "folded", count: 3 });
});

const marked = (lines: DiffLine[]) =>
  lines.flatMap((line) => (line.kind === "line" ? changed(line.parts) : []));

test("a line whose only change is its Markdown is marked whole", () => {
  const { before } = diffLines("## Limits\nSame", "### Limits\nSame");
  expect(marked(before)).toEqual(["Limits"]);
});

test.each([1000, 1001])("folds the unchanged middle of %i lines", (count) => {
  const middle = "Đồ thị 🗺️\n".repeat(count - 2);
  const { before, after } = diffLines(
    `## Limits\n${middle}Cho phép một`,
    `### Limits\n${middle}Cho phép hai`,
  );
  for (const side of [before, after]) {
    expect(side).toHaveLength(3);
    expect(side[1]).toEqual({ kind: "same", count: count - 2 });
  }
  expect(marked(before)).toEqual(["Limits", "một"]);
  expect(marked(after)).toEqual(["Limits", "hai"]);
});

test.each(["insert", "delete"])(
  "can %s a long block between kept lines",
  (edit) => {
    // A single block this long exceeds the JS function argument limit.
    const block = "a\n".repeat(139_999) + "z";
    const short = "Title\nEnd";
    const long = `Title\n${block}\nEnd`;
    const { before, after } =
      edit === "insert" ? diffLines(short, long) : diffLines(long, short);
    const kept = { kind: "same", count: 1 };
    expect(edit === "insert" ? before : after).toEqual([kept, kept]);
    const expanded = edit === "insert" ? after : before;
    expect(expanded[0]).toEqual(kept);
    expect(expanded.at(-1)).toEqual(kept);
    expect(marked(expanded).join("\n")).toBe(block);
  },
);

test("a very large rewrite is replaced whole around the lines it kept", () => {
  const text = (side: string) =>
    [
      "Title",
      ...Array.from({ length: 1001 }, (_, i) => `${side} ${i}`),
      "End",
    ].join("\n");
  const { before } = diffLines(text("old"), text("new"));
  expect(before[0]).toEqual({ kind: "same", count: 1 });
  expect(before.at(-1)).toEqual({ kind: "same", count: 1 });
  expect(marked(before)).toHaveLength(1001);
});

test("only the bounded comparison can follow shifted lines", () => {
  const moved = Array.from({ length: 999 }, (_, i) => "line" + i).join("\n");
  const atLimit = diffLines(moved + "\nold", "new\n" + moved);
  expect(marked(atLimit.before)).toEqual(["old"]);
  expect(marked(atLimit.after)).toEqual(["new"]);

  const previous = moved + "\nold";
  const current = "new\nextra\n" + moved;
  const { before, after } = diffLines(previous, current);
  expect(marked(before).join("\n")).toBe(previous);
  expect(marked(after).join("\n")).toBe(current);
});
