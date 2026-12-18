const states = [
  "ready",
  "loading",
  "empty",
  "unavailable",
  "refreshing",
] as const;
export type ContentState = { initial: (typeof states)[number] };
export const contentStates = {
  initial: { control: "select" as const, options: [...states] },
};
export const readGuidance =
  "Required — reserve the reading area for the first load. Distinguish a filter with no results from a failed read. Retry in place and keep the current content mounted during a refresh. Default — use the header action to start a refresh. The preview pauses it until Finish refresh so you can inspect and interact with the previous result.";
