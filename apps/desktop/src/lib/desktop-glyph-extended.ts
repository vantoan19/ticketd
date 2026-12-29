const drawings = import.meta.glob<string>("../assets/icons/svg/*.svg", {
  eager: true,
  query: "?raw",
  import: "default",
});

/** All checked-in desktop SVG inner markup keyed by icons.json path ("svg/...svg"). */
export const extendedDrawings: Record<string, string> = Object.fromEntries(
  Object.entries(drawings).map(([key, value]) => [
    key.slice("../assets/icons/".length),
    value,
  ]),
);
