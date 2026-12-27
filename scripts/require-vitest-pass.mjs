// Vitest accepts a suite made entirely of skipped or todo tests.
export default class RequireVitestPass {
  onTestRunEnd(modules, _errors, reason) {
    if (
      reason === "passed" &&
      modules.every((file) => file.children.allTests("passed").next().done)
    ) {
      console.error("No Vitest test passed in this workspace.");
      process.exitCode = 1;
    }
  }
}
