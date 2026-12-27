import { useEffect, useRef, type RefObject } from "react";

/** A ref that always holds the latest rendered `value`, for effects and event handlers. */
export function useLatestRef<T>(value: T): RefObject<T> {
  const ref = useRef(value);
  useEffect(() => {
    ref.current = value;
  }, [value]);
  return ref;
}
