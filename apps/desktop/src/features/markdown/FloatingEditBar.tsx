import {
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import "./floating-edit-bar.css";

type EditBars = {
  active: HTMLElement | null;
  bars: Map<HTMLElement, (active: boolean) => void>;
};
const paneBars = new WeakMap<Element, EditBars>();
function activate(bars: EditBars, owner: HTMLElement) {
  bars.active = owner;
  for (const [anchor, show] of bars.bars) show(anchor === owner);
}
function hasHiddenAncestor(element: HTMLElement | null): boolean {
  return Boolean(element?.parentElement?.closest("[hidden]"));
}

/** Editing controls float inside the visible pane, outside its scrolling prose. */
export function FloatingEditBar({
  active: activeProp = true,
  status,
  controlsRef,
  onDone,
  feedback,
  actions,
}: {
  /** Inactive or hidden ticket pages suppress their portaled edit bar. */
  active?: boolean;
  status: ReactNode;
  controlsRef: (element: HTMLSpanElement | null) => void;
  onDone?: (event: MouseEvent<HTMLButtonElement>) => void;
  feedback?: ReactNode;
  actions?: ReactNode;
}) {
  const [pane, setPane] = useState<Element | null>(null);
  const [owner, setOwner] = useState<HTMLSpanElement | null>(null);
  const anchor = useRef<HTMLSpanElement | null>(null);
  const [ancestorHidden, setAncestorHidden] = useState(false);
  const [active, setActive] = useState(true);
  const enabled = activeProp && !ancestorHidden;

  const setAnchor = useCallback((element: HTMLSpanElement | null) => {
    anchor.current = element;
    setOwner(element);
    if (element) {
      setAncestorHidden(hasHiddenAncestor(element));
      setPane(
        element.closest(
          ".ticket-detail, .document-workspace, .context-view-wrapper",
        ) ?? element.parentElement,
      );
    } else {
      setPane(null);
    }
  }, []);

  useLayoutEffect(() => {
    if (!owner) return;
    const syncVisibility = () => setAncestorHidden(hasHiddenAncestor(owner));
    syncVisibility();
    const observer = new MutationObserver(syncVisibility);
    for (let node = owner.parentElement; node; node = node.parentElement) {
      observer.observe(node, { attributes: true, attributeFilter: ["hidden"] });
    }
    return () => observer.disconnect();
  }, [owner]);

  useLayoutEffect(() => {
    if (!pane || !owner || !enabled) return;
    let bars = paneBars.get(pane);
    if (!bars) {
      bars = { active: null, bars: new Map() };
      paneBars.set(pane, bars);
    }
    const registry = bars;
    registry.bars.set(owner, setActive);
    activate(registry, owner);
    const focus = (event: Event) => {
      if (
        event.target instanceof Node &&
        owner.parentElement?.contains(event.target)
      )
        activate(registry, owner);
    };
    pane.addEventListener("focusin", focus);
    return () => {
      pane.removeEventListener("focusin", focus);
      registry.bars.delete(owner);
      if (registry.active === owner) {
        const previous = [...registry.bars.keys()].at(-1);
        if (previous) activate(registry, previous);
        else paneBars.delete(pane);
      }
    };
  }, [pane, owner, enabled]);

  const effectiveActive = enabled && active;

  return (
    <>
      <span hidden ref={setAnchor} />
      {enabled &&
        pane &&
        createPortal(
          <div
            className="floating-edit-position"
            hidden={!effectiveActive && !feedback}
            data-inactive={!effectiveActive || undefined}
          >
            {feedback && (
              <div className="floating-edit-feedback">{feedback}</div>
            )}
            <div
              role="group"
              aria-label="Edit controls"
              className="floating-edit-bar"
              hidden={!active}
            >
              <span className="floating-edit-status">{status}</span>
              <span ref={controlsRef} className="floating-edit-tools" />
              {actions}
              {onDone && (
                <Button
                  size="compact"
                  aria-label="Done editing"
                  aria-keyshortcuts="Escape"
                  onClick={onDone}
                >
                  <DesktopIcon
                    name="Check"
                    size={14}
                    data-icon="inline-start"
                  />
                  Done
                  <ButtonKeyHint>Esc</ButtonKeyHint>
                </Button>
              )}
            </div>
          </div>,
          pane,
        )}
    </>
  );
}
