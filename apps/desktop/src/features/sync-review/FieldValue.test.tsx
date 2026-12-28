// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { FieldValue } from "./FieldValue";

afterEach(cleanup);

test("a Project's own status has no icon, a built-in one keeps its icon", () => {
  const own = render(<FieldValue field="status" value="Scheduled" />);
  expect(own.container.textContent).toBe("Scheduled");
  expect(own.container.querySelector("svg")).toBeNull();
  own.unmount();
  const builtIn = render(<FieldValue field="status" value="In progress" />);
  expect(builtIn.container.querySelector("svg.status-glyph")).not.toBeNull();
});
