import { Component, createRef, type ReactNode } from "react";
import { cancelFrame, frame } from "motion/react";
import { keepActivityAnchor, scrollParent } from "./detail-scroll";
import { spring } from "@/lib/motion-tokens";

type Props = {
  active: boolean;
  hidden: boolean;
  reportId: string | undefined;
  view: "updates" | "all";
  earlierOpen: boolean;
  targetKey: number | undefined;
  children: ReactNode;
};

type Snapshot = {
  scroller: HTMLElement;
  landmarks: { node: HTMLElement; top: number }[];
  sectionTop: number;
};

const landmarkSelector =
  '[data-slot="section-header"], .activity-composer, [data-update-id], [data-earlier], .activity-earlier, [data-slot="event-group"]';

const topOf = (element: HTMLElement) => element.getBoundingClientRect().top;

/**
 * Keep the visible part of Activity in place when the card and timeline trade
 * the same report. Only a snapshot before the commit can see the old rows.
 */
export class ActivityScrollSection extends Component<Props> {
  private section = createRef<HTMLElement>();
  private scrollHold:
    { scroller: HTMLElement; release: () => void } | undefined;

  selectedUpdate(id: string) {
    // Selection can change on a mounted Motion row, which keeps its original ref.
    const row = this.section.current?.querySelector<HTMLLIElement>(
      'li[tabindex="-1"][data-update-id]',
    );
    return row?.dataset.updateId === id ? row : null;
  }

  replyButton(id: string) {
    const rows =
      this.section.current?.querySelectorAll<HTMLElement>("[data-update-id]");
    for (const row of rows ?? []) {
      if (row.dataset.updateId === id)
        return row.querySelector<HTMLElement>("[data-reply-trigger]");
    }
    return null;
  }

  private changedView(previous: Props) {
    const { view, earlierOpen, targetKey } = this.props;
    return (
      previous.view !== view ||
      previous.earlierOpen !== earlierOpen ||
      previous.targetKey !== targetKey
    );
  }

  getSnapshotBeforeUpdate(previous: Props): Snapshot | null {
    const { active, hidden, reportId } = this.props;
    const section = this.section.current;
    if (
      !section ||
      !active ||
      !previous.active ||
      hidden ||
      previous.hidden ||
      previous.reportId === reportId ||
      this.changedView(previous)
    )
      return null;

    const scroller = scrollParent(section);
    if (!scroller?.scrollTop) return null;
    const viewport = scroller.getBoundingClientRect();
    const area = section.getBoundingClientRect();
    if (area.top >= viewport.bottom || area.bottom <= viewport.top) return null;
    const landmarks = [];
    for (const node of section.querySelectorAll<HTMLElement>(
      landmarkSelector,
    )) {
      const { top, bottom } = node.getBoundingClientRect();
      if (bottom > viewport.top && top < viewport.bottom && top < bottom)
        landmarks.push({ node, top });
    }
    section.dataset.preservingScroll = "true";
    return { scroller, landmarks, sectionTop: area.top };
  }

  componentDidUpdate(
    previous: Props,
    _state: unknown,
    snapshot: Snapshot | null,
  ) {
    const section = this.section.current;
    if (
      !section ||
      !this.props.active ||
      this.props.hidden ||
      this.changedView(previous) ||
      (this.scrollHold && scrollParent(section) !== this.scrollHold.scroller)
    ) {
      this.scrollHold?.release();
      this.scrollHold = undefined;
      return;
    }
    if (!snapshot) return;

    this.scrollHold?.release();
    this.scrollHold = {
      scroller: snapshot.scroller,
      release: followActivityLandmark(section, snapshot),
    };
  }

  componentWillUnmount() {
    this.scrollHold?.release();
  }

  render() {
    return (
      <section
        ref={this.section}
        className="activity"
        aria-label="Activity"
        hidden={this.props.hidden}
      >
        {this.props.children}
      </section>
    );
  }
}

function followActivityLandmark(section: HTMLElement, snapshot: Snapshot) {
  section.dataset.preservingScroll = "true";
  const { scroller, landmarks, sectionTop } = snapshot;
  let anchor = section;
  let anchorTop = sectionTop;
  for (const { node, top } of landmarks) {
    const updateId = node.dataset.updateId;
    const current = section.contains(node)
      ? node
      : updateId !== undefined
        ? [...section.querySelectorAll<HTMLElement>("[data-update-id]")].find(
            (candidate) => candidate.dataset.updateId === updateId,
          )
        : undefined;
    if (!current) continue;
    anchor = current;
    anchorTop = top;
    break;
  }

  const end = () => scroller.scrollHeight - scroller.clientHeight;
  let reserve = 0;
  let lastTop = scroller.scrollTop;
  const anchorViewport = () => {
    const target = Math.max(0, scroller.scrollTop + topOf(anchor) - anchorTop);
    const extra = target - end();
    // Ignore the browser's one-pixel rounding at the end of the pane.
    if (extra > 1) {
      reserve += Math.ceil(extra);
      section.style.paddingBlockEnd = `${reserve}px`;
    }
    scroller.scrollTop = target;
    lastTop = scroller.scrollTop;
  };
  const clearRange = () => {
    reserve = 0;
    section.style.removeProperty("padding-block-end");
    scroller.removeEventListener("scroll", trim);
  };
  const trim = () => {
    const available = Math.max(0, Math.floor(end() - scroller.scrollTop));
    reserve -= available;
    if (reserve <= 0) clearRange();
    else section.style.paddingBlockEnd = `${reserve}px`;
  };

  anchor.dataset.activityScrollAnchor = "true";
  anchorViewport();
  const deadline =
    performance.now() +
    Math.max(spring("smooth").duration, spring("glide").duration) * 1000;
  const page = section.closest(".detail-content");
  let frames = 0;
  let tracking = true;
  const finish = () => {
    if (!tracking) return;
    tracking = false;
    cancelFrame(follow);
    releaseAnchor();
    delete section.dataset.preservingScroll;
    delete anchor.dataset.activityScrollAnchor;
    scroller.removeEventListener("wheel", finish);
    if (reserve) trim();
    if (reserve) scroller.addEventListener("scroll", trim, { passive: true });
  };
  const keepAnchor = () => {
    const top = scroller.scrollTop;
    const clamped = top < lastTop && top + 1 >= end();
    // Scroll commands and inputs win over the background layout change.
    if (
      !section.contains(anchor) ||
      (Math.abs(top - lastTop) > 1 && !clamped)
    ) {
      finish();
      return false;
    }
    anchorViewport();
    return true;
  };
  const follow = ({ timestamp }: { timestamp: number }) => {
    if (!keepAnchor()) return;
    frames += 1;
    if (
      timestamp < deadline ||
      frames < 2 ||
      page?.querySelector(".ticket-decision-content[data-resizing]") ||
      (anchor.style.transform !== "" && anchor.style.transform !== "none")
    ) {
      frame.postRender(follow);
    } else {
      // Recalculate once against the natural height after the layouts settle.
      clearRange();
      anchorViewport();
      finish();
    }
  };
  // Descendants can commit measurements in layout effects after the first
  // scroll write. Read the final geometry again before the browser paints.
  queueMicrotask(() => {
    if (tracking) keepAnchor();
  });
  // A card resized by ResizeObserver can change height after this frame's
  // timeline pass. Restore the same anchor at that resize too.
  const releaseAnchor = keepActivityAnchor(scroller, keepAnchor);
  frame.postRender(follow);
  scroller.addEventListener("wheel", finish, { passive: true });
  return () => {
    finish();
    clearRange();
  };
}
