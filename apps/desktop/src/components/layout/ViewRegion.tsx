import { Component, createRef, type ReactNode } from "react";
import { exitDuration } from "@/lib/motion-tokens";
import { arrivePage, leave, ownsEntrance } from "./arrive";
import { copyPage } from "./departure";
import {
  PageLeaveContext,
  type PageLeaveSubscribe,
} from "@/components/ui/page-leave";

type Props = {
  /** Names the page on show; a new value is a switch of pages. */
  page: string;
  children: ReactNode;
};

/** A page that was on show before the switch: where it was and what it looked like. */
type Departing = {
  left: number;
  top: number;
  width: number;
  height: number;
} & ReturnType<typeof copyPage>;

/**
 * Switching pages (DESIGN.md section 12). The pages inside come and go in two
 * ways: some stay mounted and toggle `hidden`, others mount per visit. Either
 * way the old page is gone from the document by the time the new one commits,
 * so this region keeps a picture of it: before React updates the DOM it copies
 * what is on show, and afterwards lays the copy over the panel to fade out
 * (150ms, slight blur) while the new page waits that long and then arrives:
 * its header fades up, then its visible rows follow a stagger step apart
 * (`arrivePage`). A page that choreographs its own entrance marks its root
 * `data-own-entrance` and is left to do so. The copy is only a picture: inert,
 * hidden from assistive technology, and out of live id lookups. It takes no
 * pointer input and starts no animations. While a copy is on show the region
 * carries `data-departing`, which holds the new page's own entrance.
 *
 * It is a layout-free wrapper (`display: contents`), so pages lay out exactly
 * as they would without it. With reduced motion, or while a key repeats or
 * clicks are rapid, there is no exit and no wait: the page just changes.
 */
export class ViewRegion extends Component<Props> {
  private region = createRef<HTMLDivElement>();
  private pictures = new Set<HTMLElement>();
  private leaveListeners = new Set<() => void>();
  private subscribeLeave: PageLeaveSubscribe = (listener) => {
    this.leaveListeners.add(listener);
    return () => {
      this.leaveListeners.delete(listener);
    };
  };

  getSnapshotBeforeUpdate(previous: Props): Departing[] | null {
    const region = this.region.current;
    if (previous.page === this.props.page || !region) return null;
    if (exitDuration() === 0 || typeof region.animate !== "function")
      return null;
    const panel = region.parentElement;
    if (!panel) return null;
    const origin = panel.getBoundingClientRect();
    const departing: Departing[] = [];
    for (const page of region.children) {
      if (!(page instanceof HTMLElement) || page.getClientRects().length === 0)
        continue;
      const box = page.getBoundingClientRect();
      departing.push({
        left: box.left - origin.left,
        top: box.top - origin.top,
        width: box.width,
        height: box.height,
        ...copyPage(page, origin),
      });
    }
    return departing;
  }

  componentDidUpdate(
    previous: Props,
    _state: unknown,
    departing: Departing[] | null,
  ) {
    const region = this.region.current;
    if (previous.page === this.props.page || !region) return;
    for (const listener of [...this.leaveListeners]) listener();
    const panel = region.parentElement;
    if (!departing) this.clearPictures();
    if (panel && departing) {
      for (const picture of departing) {
        const frame = show(panel, picture);
        this.pictures.add(frame);
        if (region.querySelector("[data-own-entrance]"))
          region.setAttribute("data-departing", "");
        leave(frame, () => {
          frame.remove();
          this.pictures.delete(frame);
          if (this.pictures.size === 0)
            region.removeAttribute("data-departing");
        });
      }
    }
    for (const page of region.children)
      if (
        page instanceof HTMLElement &&
        page.getClientRects().length > 0 &&
        !page.hasAttribute("data-leaving") &&
        !ownsEntrance(page)
      )
        // With no picture there is no old page to wait for.
        arrivePage(page, departing?.length ? exitDuration() : 0);
  }

  componentWillUnmount() {
    this.clearPictures();
  }

  private clearPictures() {
    for (const frame of this.pictures) {
      for (const animation of frame.getAnimations?.() ?? []) animation.cancel();
      frame.remove();
    }
    this.pictures.clear();
    this.region.current?.removeAttribute("data-departing");
  }

  render() {
    return (
      <div ref={this.region} data-slot="view-region" className="view-region">
        <PageLeaveContext value={this.subscribeLeave}>
          {this.props.children}
        </PageLeaveContext>
      </div>
    );
  }
}

/** The departing page as a still picture over the panel, fading away. */
function show(
  panel: HTMLElement,
  { image, scroll, left, top, width, height }: Departing,
) {
  const frame = document.createElement("div");
  frame.className = "view-departing";
  frame.setAttribute("aria-hidden", "true");
  frame.setAttribute("inert", "");
  frame.style.cssText = `left:${left}px;top:${top}px;width:${width}px;height:${height}px`;
  frame.append(image);
  // Scrolling only takes once the copy is laid out.
  panel.append(frame);
  for (const offset of scroll) {
    if (offset.top) offset.element.scrollTop = offset.top;
    if (offset.left) offset.element.scrollLeft = offset.left;
  }
  return frame;
}
