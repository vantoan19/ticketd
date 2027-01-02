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

test("a Chat's File is saved from its Chat, and linked only when chosen", async () => {
  const user = userEvent.setup();
  const saved: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "artifact_save_options")
      return {
        filename: "cover.png",
        suggested_type: "image",
        links: [{ kind: "ticket", record: "T-1", label: "T-1" }],
        owner: null,
        continuations: [],
      };
    if (command !== "save_artifact") return undefined;
    saved.push((args as { input: unknown }).input);
    return artifactView;
  });
  const source = {
    kind: "chat_file",
    chat_id: "chat-1",
    file: { kind: "sent", id: "sent-1" },
  } as const;
  const onSaved = vi.fn();
  render(
    <SaveArtifactDialog
      source={source}
      onClose={() => {}}
      onSaved={onSaved}
      onConflict={() => {}}
    />,
    { wrapper: TestReads },
  );
  await user.click(
    await screen.findByRole("checkbox", { name: "Link to T-1" }),
  );
  expect(screen.queryByRole("button", { name: "Keep as File" })).toBeNull();
  await user.type(
    screen.getByRole("textbox", { name: "Artifact title" }),
    "Cover",
  );
  await user.click(screen.getByRole("button", { name: "Save new" }));
  await vi.waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
  expect(saved).toEqual([
    {
      title: "Cover",
      artifact_type: "image",
      source,
      link: { kind: "ticket", record: "T-1" },
    },
  ]);
});

test("saving an unavailable Step picture reports the failure without accepting a save", async () => {
  const user = userEvent.setup();
  const onSaved = vi.fn();
  mockIPC((command) => {
    if (command === "artifact_save_options")
      return {
        filename: "screenshot.png",
        suggested_type: "image",
        links: [],
        owner: null,
        continuations: [],
      };
    if (command === "save_artifact")
      return Promise.reject({
        code: "artifact",
        message: "The picture is no longer available.",
      });
  });
  render(
    <SaveArtifactDialog
      source={{ kind: "step_picture", chat_id: "chat-1", id: "picture-1" }}
      onClose={() => {}}
      onSaved={onSaved}
      onConflict={() => {}}
    />,
    { wrapper: TestReads },
  );
  const title = await screen.findByRole("textbox", { name: "Artifact title" });
  await user.type(title, "Checkout");
  await user.click(screen.getByRole("button", { name: "Save new" }));
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(onSaved).not.toHaveBeenCalled();
});
