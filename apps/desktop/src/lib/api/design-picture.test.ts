// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { designPictures } from "./design-picture";

afterEach(clearMocks);

test("saving a picture rejects an answer that says neither that it was written nor that it was not", async () => {
  mockIPC(() => "saved");
  await expect(
    designPictures.save(
      {
        artifactId: "a1",
        versionId: "v1",
        screen: null,
        width: 1280,
        dark: false,
      },
      "/tmp/picture.png",
    ),
  ).rejects.toThrow();
});
