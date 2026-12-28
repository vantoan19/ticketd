import type { ProfilerOnRenderCallback } from "react";

type Fiber = {
  tag: number;
  flags: number;
  child: Fiber | null;
  sibling: Fiber | null;
  alternate: Fiber | null;
  stateNode?: { current?: Fiber | null } | null;
  memoizedProps?: { id?: string } | null;
};

// React 19 fiber tags for rendered components and Profiler boundaries.
const COMPONENT_TAGS = new Set([0, 1, 11, 14, 15]);
const PROFILER_TAG = 12;
const PERFORMED_WORK = 1;

function findContainerFiber(container: Element): Fiber | null {
  const key = Object.keys(container).find((name) =>
    name.startsWith("__reactContainer$"),
  );
  if (!key) return null;
  // __reactContainer$ points at the initial HostRoot fiber; follow FiberRoot.current
  // so every swap between double-buffered trees inspects the live committed tree.
  const hostRoot = ((container as unknown as Record<string, unknown>)[key] ??
    null) as Fiber | null;
  return hostRoot?.stateNode?.current ?? hostRoot;
}

function findProfilerFiber(root: Fiber | null, id: string): Fiber | null {
  if (!root) return null;
  const stack: Fiber[] = [root];
  while (stack.length > 0) {
    const fiber = stack.pop()!;
    if (fiber.tag === PROFILER_TAG && fiber.memoizedProps?.id === id) {
      return fiber;
    }
    if (fiber.sibling) stack.push(fiber.sibling);
    if (fiber.child) stack.push(fiber.child);
  }
  return null;
}

function snapshotSubtree(profiler: Fiber): Set<Fiber> {
  const fibers = new Set<Fiber>();
  if (!profiler.child) return fibers;
  const stack: Fiber[] = [profiler.child];
  while (stack.length > 0) {
    const fiber = stack.pop()!;
    fibers.add(fiber);
    if (fiber.sibling) stack.push(fiber.sibling);
    if (fiber.child) stack.push(fiber.child);
  }
  return fibers;
}

export type ComponentDrawCounter = {
  attach: (container: Element) => void;
  onRender: ProfilerOnRenderCallback;
  reset: () => void;
  draws: (id?: string) => number;
  total: () => number;
};

/**
 * Counts rendered React component fibers inside each `<Profiler id={...}>` subtree
 * across commits (rather than counting commits themselves).
 */
export function createComponentDrawCounter(): ComponentDrawCounter {
  let attachedContainer: Element | null = null;
  const prevFibers = new Map<string, Set<Fiber>>();
  const counts = new Map<string, number>();
  const knownIds = new Set<string>();

  const onRender: ProfilerOnRenderCallback = (id) => {
    knownIds.add(id);
    if (!attachedContainer) return;
    const root = findContainerFiber(attachedContainer);
    const profiler = findProfilerFiber(root, id);
    if (!profiler) return;
    const prev = prevFibers.get(id) ?? new Set<Fiber>();
    const next = snapshotSubtree(profiler);
    let rendered = 0;
    for (const fiber of next) {
      if (
        COMPONENT_TAGS.has(fiber.tag) &&
        !prev.has(fiber) &&
        (fiber.flags & PERFORMED_WORK) !== 0
      ) {
        rendered += 1;
      }
    }
    if (rendered > 0) {
      counts.set(id, (counts.get(id) ?? 0) + rendered);
    }
    prevFibers.set(id, next);
  };

  return {
    attach(container: Element) {
      attachedContainer = container;
    },
    onRender,
    reset() {
      counts.clear();
      prevFibers.clear();
      if (!attachedContainer) return;
      const root = findContainerFiber(attachedContainer);
      for (const id of knownIds) {
        const profiler = findProfilerFiber(root, id);
        if (profiler) prevFibers.set(id, snapshotSubtree(profiler));
      }
    },
    draws(id?: string) {
      if (id === undefined) return this.total();
      return counts.get(id) ?? 0;
    },
    total() {
      let sum = 0;
      for (const value of counts.values()) sum += value;
      return sum;
    },
  };
}
