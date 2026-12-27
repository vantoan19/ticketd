import assert from "node:assert/strict";
import { test } from "node:test";
import { ESLint } from "eslint";

test("Catalog components and colocated stories reject arbitrary styles, native titles and raw failures", async () => {
  const eslint = new ESLint();
  for (const filePath of [
    "apps/design-system/Fixture.tsx",
    "apps/desktop/src/Fixture.stories.tsx",
  ]) {
    const [result] = await eslint.lintText(
      `export function Fixture({reason}: {reason:unknown}) {
 return <p title="raw" className="w-[248px] text-red-500">{String(reason)}</p>;
 }`,
      { filePath },
    );
    for (const pattern of [
      /no-arbitrary-values/,
      /no-raw-colors/,
      /native title/,
      /Raw failure/,
    ])
      assert.ok(
        result.messages.some(({ ruleId, message }) =>
          pattern.test(ruleId + " " + message),
        ),
        filePath + " " + pattern,
      );
  }
});
