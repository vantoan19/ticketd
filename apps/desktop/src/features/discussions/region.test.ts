import { describe, expect, test } from "vitest";
import { moveRegion, regionBetween, regionStyle } from "./region";

describe("image regions", () => {
  test("a drag in any direction gives the same rectangle inside the image", () => {
    const region = { kind: "image_region", x: 2000, y: 2000 };
    expect(regionBetween({ x: 0.6, y: 0.5 }, { x: 0.2, y: 0.2 })).toEqual({
      ...region,
      width: 4000,
      height: 3000,
    });
    expect(regionBetween({ x: -1, y: 0.2 }, { x: 2, y: 0.2 })).toEqual({
      kind: "image_region",
      x: 0,
      y: 2000,
      width: 10000,
      height: 0,
    });
  });

  test("arrows move a region and Shift resizes it without leaving the image", () => {
    let region = regionBetween({ x: 0.99, y: 0.5 }, { x: 0.99, y: 0.5 });
    region = moveRegion(region, "ArrowRight", false)!;
    expect(region.x).toBe(10000);
    region = moveRegion(region, "ArrowLeft", false)!;
    expect(region.x).toBe(9800);
    region = moveRegion(region, "ArrowRight", true)!;
    expect(region.width).toBe(200);
    region = moveRegion(region, "ArrowRight", true)!;
    expect(region.width).toBe(200);
    expect(moveRegion(region, "a", false)).toBeNull();
  });

  test("a region is drawn in percentages of the picture", () => {
    expect(
      regionStyle({
        kind: "image_region",
        x: 2500,
        y: 1000,
        width: 5000,
        height: 250,
      }),
    ).toEqual({ left: "25%", top: "10%", width: "50%", height: "2.5%" });
  });
});
