import type { FeatureBundle } from "motion/react";

let syncFeatures: FeatureBundle | undefined;

/** Test-only hook so jsdom motion tests get synchronous features on frame 0. */
export function setSyncMotionFeatures(features: FeatureBundle) {
  syncFeatures = features;
}

export const loadMotionFeatures = () =>
  import("./motion-features").then((module) => module.default);

export function motionFeatures(): FeatureBundle | typeof loadMotionFeatures {
  return syncFeatures ?? loadMotionFeatures;
}
