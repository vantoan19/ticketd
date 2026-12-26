// @vitest-environment jsdom
import { cleanup, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { Attachment } from "@/lib/api/attachments";
import { SaveAsArtifactContext, useSaveAsArtifact } from "./save-as-artifact";

afterEach(cleanup);

const kept: Attachment = {
  id: "file-1",
  display_name: "cover.png",
  original_filename: "cover.png",
  size_bytes: 1,
  kind: "local_snapshot",
  locator: "attachments/cover.png",
};

test("only a File ticketd keeps can be saved as an Artifact", () => {
  vi.useFakeTimers();
  const save = vi.fn();
  const { result } = renderHook(useSaveAsArtifact, {
    wrapper: ({ children }: { children: ReactNode }) => (
      <SaveAsArtifactContext value={save}>{children}</SaveAsArtifactContext>
    ),
  });
  expect(
    result.current({ ...kept, kind: "external_reference" }),
  ).toBeUndefined();
  result.current(kept)?.();
  vi.runAllTimers();
  expect(save).toHaveBeenCalledWith("file-1");
  vi.useRealTimers();
});
