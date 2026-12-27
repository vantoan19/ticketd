import { expect, test } from "vitest";
import type { Preview } from "./use-attachment-preview";
import { previewPlaces, showsPicture } from "./preview-places";

/** What the core reports about a File, in the statuses it really uses. */
const reported = (name: string, info: Record<string, unknown>) =>
  ({
    file: { original_filename: name },
    info: { media_type: null, ...info },
  }) as unknown as Preview;

test("a PDF and a web page hold places although the core calls them unsupported", () => {
  const unsupported = (name: string, flags: Record<string, unknown>) =>
    previewPlaces(reported(name, { status: "unsupported", ...flags }));
  expect(unsupported("guide.pdf", { pdf: true })).toBe("pdf");
  expect(unsupported("report.html", { html: true })).toBe("html");
  expect(unsupported("site.zip", { html_bundle_pending: true })).toBe("html");
  expect(unsupported("notes.bin", {})).toBeNull();
});

test("a recording holds places once it can be played", () => {
  const media = { media_type: "audio/mpeg" };
  expect(
    previewPlaces(reported("a.mp3", { status: "available", ...media })),
  ).toBe("media");
  expect(
    previewPlaces(reported("a.mp3", { status: "too_large", ...media })),
  ).toBeNull();
});

test("a drawn SVG takes regions like any picture, its source text does not", () => {
  const svg = (total_bytes: number) =>
    showsPicture(
      reported("logo.svg", {
        status: "unsupported",
        text: { partial: false, total_bytes },
      }),
    );
  expect(svg(2_000)).toBe(true);
  expect(svg(6 * 1024 * 1024)).toBe(false);
  expect(
    showsPicture(
      reported("a.png", { status: "available", media_type: "image/png" }),
    ),
  ).toBe(true);
});
