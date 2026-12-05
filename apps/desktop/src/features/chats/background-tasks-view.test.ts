import { expect, test } from "vitest";
import { backgroundTaskSchema } from "./client";
import view from "./background-tasks-view.fixture.json";

// What the desktop's view model sends for a Chat's background tasks: the Rust test
// `background_task_views_match_the_pinned_fixture_the_frontend_parses` holds the file to
// the real output.
test("the pinned view of every harness parses as background tasks", () => {
  for (const [harness, tasks] of Object.entries(view)) {
    expect(tasks.length, harness).toBeGreaterThan(0);
    for (const task of tasks) {
      expect(
        backgroundTaskSchema.safeParse(task).success,
        `${harness}/${task.id}`,
      ).toBe(true);
    }
  }
});

test("a running Claude task offers Stop and stored output, an ended one reads its file", () => {
  const [running, , done, stopped, lost] = view["claude-code"].map((task) =>
    backgroundTaskSchema.parse(task),
  );
  expect(running).toMatchObject({
    stoppable: true,
    output_source: "rpc",
    owner: "sa-tests",
  });
  expect(done).toMatchObject({ stoppable: false, output_source: "file" });
  expect(stopped).toMatchObject({
    stopped_by: "person",
    output_source: "file",
  });
  expect(lost).toMatchObject({
    state: "lost",
    output_source: "none",
    output_available: false,
  });
});

test("a Codex task carries the exit code the harness reported", () => {
  expect(backgroundTaskSchema.parse(view.codex[0])).toMatchObject({
    state: "failed",
    exit_code: 1,
  });
});
