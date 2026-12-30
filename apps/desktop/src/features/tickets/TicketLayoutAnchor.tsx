import { Component, type RefObject } from "react";
import { createPortal } from "react-dom";
import { lazyView } from "@/app/lazy-view";
import { Badge } from "@/components/ui/badge";
import { Reference } from "@/components/ui/reference";
import { spring } from "@/lib/motion-tokens";
import type { Flight } from "./board-motion";

const LazyFlightCard = lazyView(() =>
  import("./board-motion").then((module) => module.FlightCard),
);

type Props = {
  pane: RefObject<HTMLElement | null>;
  layout: "list" | "board";
  visible: boolean;
  scope: string;
  reference: string | null | undefined;
  title: string | undefined;
};

function visibleAnchor({ pane, layout, reference }: Props) {
  if (!reference) return;
  const row = pane.current?.querySelector<HTMLElement>(
    layout === "board"
      ? `button[data-board-reference="${reference}"]`
      : `.ticket-rows button[data-ticket-reference="${reference}"]`,
  );
  if (!row || row.closest("[hidden], [inert]")) return;
  const box = row.getBoundingClientRect();
  if (!box.width || !box.height) return;
  for (const selector of [
    ".ticket-scroll",
    ".ticket-board",
    ".board-column-body",
  ]) {
    const scroll = row.closest(selector)?.getBoundingClientRect();
    if (
      scroll &&
      (box.top < scroll.top ||
        box.bottom > scroll.bottom ||
        box.left < scroll.left ||
        box.right > scroll.right)
    )
      return;
  }
  return box;
}

/** Carries one visible ticket across layouts, including when its next page arrives later. */
type State = { flight: (Flight & { title: string }) | null };

export class TicketLayoutAnchor extends Component<Props, State> {
  state: State = { flight: null };
  private stopWatching: (() => void) | undefined;
  private serial = 0;

  getSnapshotBeforeUpdate(previous: Props) {
    if (
      !previous.visible ||
      !this.props.visible ||
      previous.layout === this.props.layout ||
      previous.scope !== this.props.scope ||
      previous.reference !== this.props.reference ||
      !spring("travel").duration
    )
      return null;
    return visibleAnchor(previous) ?? null;
  }

  componentDidUpdate(previous: Props, _state: unknown, origin: DOMRect | null) {
    if (
      previous.layout === this.props.layout &&
      previous.scope === this.props.scope &&
      previous.visible === this.props.visible &&
      previous.reference === this.props.reference
    )
      return;
    this.stopWatching?.();
    this.land();
    const { pane, reference } = this.props;
    const { title } = previous;
    if (!origin || !pane.current || !reference || title === undefined) return;

    const arrive = () => {
      const box = visibleAnchor(this.props);
      if (!box) return;
      this.stopWatching?.();
      if (!spring("travel").duration) return;
      window.addEventListener("resize", this.land, { once: true });
      this.setState({
        flight: {
          reference,
          title,
          kind: "live",
          from: { left: origin.left, top: origin.top },
          to: { left: box.left, top: box.top, width: box.width },
          serial: ++this.serial,
        },
      });
    };
    const observer = new MutationObserver(arrive);
    observer.observe(pane.current, { childList: true, subtree: true });
    // A delayed page or a hidden anchor must not start an unrelated flight later.
    const stop = () => {
      observer.disconnect();
      clearTimeout(timeout);
      window.removeEventListener("resize", stop);
      this.stopWatching = undefined;
    };
    const timeout = window.setTimeout(stop, spring("travel").duration * 1000);
    window.addEventListener("resize", stop, { once: true });
    this.stopWatching = stop;
    arrive();
  }

  componentWillUnmount() {
    this.stopWatching?.();
    window.removeEventListener("resize", this.land);
  }

  private land = () => {
    window.removeEventListener("resize", this.land);
    if (this.state.flight) this.setState({ flight: null });
  };

  render() {
    const { flight } = this.state;
    const { reference, visible } = this.props;
    if (!flight || !visible || reference !== flight.reference) return null;
    return createPortal(
      <LazyFlightCard flight={flight} onLand={this.land}>
        <Badge variant="record">
          <Reference>{flight.reference}</Reference>
          <span className="truncate">{flight.title}</span>
        </Badge>
      </LazyFlightCard>,
      document.body,
    );
  }
}
