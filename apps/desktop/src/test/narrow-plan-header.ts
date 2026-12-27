/**
 * jsdom lays nothing out. This reports the width the Tabs panel leaves a Plan's
 * header, which is what folds its view switch into a menu.
 */
export function watchPlanHeaderWidth() {
  const RealResizeObserver = window.ResizeObserver;
  let report: ((width: number) => void) | undefined;
  window.ResizeObserver = class extends RealResizeObserver {
    private readonly send: (width: number) => void;
    constructor(callback: ResizeObserverCallback) {
      super(callback);
      this.send = (width) =>
        callback([{ contentRect: { width } } as ResizeObserverEntry], this);
    }
    override observe(target: Element, options?: ResizeObserverOptions) {
      super.observe(target, options);
      if (target.matches(".plan-header")) report = this.send;
    }
  };
  return {
    narrow: () => report!(700),
    restore: () => {
      window.ResizeObserver = RealResizeObserver;
    },
  };
}
