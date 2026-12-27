import { createContext, useContext } from "react";

/**
 * True inside a waiting gate that already waited `--dur-loading-delay` (300 ms)
 * in JS, so nested `<Skeleton />` elements appear immediately without a second
 * CSS delay.
 */
export const WaitingImmediateContext = createContext(false);

export function useWaitingImmediate(): boolean {
  return useContext(WaitingImmediateContext);
}
