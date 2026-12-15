import {
  useEffectEvent,
  useImperativeHandle,
  useLayoutEffect,
  useState,
  type Ref,
  type RefCallback,
} from "react";

/** Radix Presence keeps closed content mounted while its CSS exit runs. */
export function useClosingOverlayRef<T extends HTMLElement>(
  forwardedRef: Ref<T> | undefined,
  returnFocus?: (element: T) => boolean,
): RefCallback<T> {
  const [element, setElement] = useState<T | null>(null);
  useImperativeHandle<T | null, T | null>(forwardedRef, () => element, [
    element,
  ]);
  const releaseFocus = useEffectEvent((overlay: T) => {
    const focused = overlay.ownerDocument.activeElement;
    if (
      focused instanceof HTMLElement &&
      overlay.contains(focused) &&
      !returnFocus?.(overlay)
    ) {
      // A mounted exit must not keep sending keys to its old focused field.
      focused.blur();
    }
  });
  useLayoutEffect(() => {
    if (!element) return;
    const update = () => {
      // Inert blocks hit testing during exit. Radix owns the inline pointer
      // styles that let an open modal receive clicks while it locks the body.
      const closed = element.dataset.state === "closed";
      if (closed) releaseFocus(element);
      element.toggleAttribute("inert", closed);
    };
    update();
    const observer = new MutationObserver(update);
    observer.observe(element, {
      attributes: true,
      attributeFilter: ["data-state"],
    });
    return () => observer.disconnect();
  }, [element]);
  return setElement;
}
