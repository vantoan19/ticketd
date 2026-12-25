// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { artifactView } from "./organize/test-fixtures";
import { SaveArtifactDialog } from "./SaveArtifactDialog";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("the suggested type can be corrected before the File is saved", async () => {
  const user = userEvent.setup();
  const saved: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "artifact_save_options")
      return {
        filename: "cover.png",
        suggested_type: "image",
        links: [],
        owner: null,
        continuations: [],
      };
    if (command !== "save_artifact") return undefined;
    saved.push((args as { input: unknown }).input);
    return artifactView;
  });
  const onSaved = vi.fn();
  render(
    <SaveArtifactDialog
      source={{ kind: "file", id: "file-1" }}
      onClose={() => {}}
      onSaved={onSaved}
      onConflict={() => {}}
    />,
    { wrapper: TestReads },
  );
  await user.click(
    await screen.findByRole("button", { name: /Artifact type:\s*Image/ }),
  );
  await user.click(screen.getByRole("menuitemradio", { name: "Design" }));
  await user.type(
    screen.getByRole("textbox", { name: "Artifact title" }),
    "Winter cover",
  );
  await user.click(screen.getByRole("button", { name: "Save new" }));
  await vi.waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
  expect(saved).toEqual([
    {
      title: "Winter cover",
      artifact_type: "design",
      source: { kind: "file", id: "file-1" },
      link: null,
    },
  ]);
});
