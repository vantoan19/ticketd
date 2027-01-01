import { expect, test } from "vitest";
import type { ProjectStatusColumn } from "@/lib/api/client";
import {
  columnById,
  layoutBoardColumns,
  statusFilterOptions,
} from "./board-columns";

test("a shared name stays selected when the view narrows to one workflow", () => {
  const bug: ProjectStatusColumn = {
    id: "bug-review",
    name: "Check",
    kind: "In review",
    color: "purple",
    default: true,
  };
  const feature: ProjectStatusColumn = {
    ...bug,
    id: "feature-check",
    kind: "In progress",
    color: "teal",
  };
  const all = layoutBoardColumns({
    scope: "kinds",
    columns: [],
    filter_statuses: [bug, feature],
  });
  const chosen = statusFilterOptions(all).find(
    (option) => option.name === "Check",
  );
  expect(chosen?.matchingIds).toEqual(["bug-review", "feature-check"]);

  const bugs = layoutBoardColumns({ scope: "workflow", columns: [bug] });
  expect(columnById(bugs, chosen!.id)).toMatchObject({
    name: "Check",
    kind: "In review",
    matchingIds: ["bug-review"],
  });
});
