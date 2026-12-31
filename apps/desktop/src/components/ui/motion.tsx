import {
  Children,
  isValidElement,
  useEffect,
  useLayoutEffect,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import { AnimatePresence, LazyMotion, m, MotionConfig } from "motion/react";
import { motionFeatures } from "./motion-loader";
import { cn } from "cn";
import {
  EXIT_VARIANT,
  INSTANT_EXIT,
  useKeptSettling,
  useKeptVisit,
} from "./page-leave";
import { installMotionGuard } from "@/lib/motion-guard";
import {
  blur,
  enterTransition,
  exitTransition,
  rise,
  spring,
  staggerDelay,
} from "@/lib/motion-tokens";
import "./motion.css";

/**
 * The Refined motion language (DESIGN.md section 12) as small pieces. Timing,
 * distances and blur come from the tokens in styles.css, so reduced motion and
 * the input guard reach every piece the same way; none of them takes a duration.
 * CSS does fades, expand, sheen and shimmer; the `motion` library does what
 * needs springs and measured layout: Appear's rise and Glide.
 */

/**
 * Mount once at the app root. Loads the motion library, follows the system's
 * reduced-motion setting, and guards input: a held key or rapid clicks make
 * motion instant (lib/motion-guard). Components use `m`, never `motion`.
 */
export function MotionProvider({ children }: { children: ReactNode }) {
  useEffect(() => installMotionGuard(), []);
  return (
    <LazyMotion features={motionFeatures()} strict>
      <MotionConfig reducedMotion="user">{children}</MotionConfig>
    </LazyMotion>
  );
}

/**
 * Keeps children that leave in place until their exit finishes. Put it around
 * a conditional `<Appear key=…>` (or any `m` element with an `exit`). When an
 * enclosing `Kept` page returns from hidden, removals that happened while it
 * was hidden settle immediately without playing an exit motion on return.
 */
export function Presence({
  custom,
  ...props
}: ComponentProps<typeof AnimatePresence>) {
  const visit = useKeptVisit();
  const settling = useKeptSettling();
  const [settledVisit, setSettledVisit] = useState(visit);
  const returning = settledVisit !== visit || settling;
  useLayoutEffect(() => {
    if (settledVisit === visit || settling) return;
    let live = true;
    let frame = requestAnimationFrame(() => {
      // Wait a second frame so async reads resuming from a hidden Visibility
      // (including answers batched by showAnswersByFrame) settle with instant exit.
      frame = requestAnimationFrame(() => {
        if (live) setSettledVisit(visit);
      });
    });
    return () => {
      live = false;
      cancelAnimationFrame(frame);
    };
  }, [settledVisit, visit, settling]);
  return (
    <AnimatePresence
      {...props}
      custom={returning && custom === undefined ? INSTANT_EXIT : custom}
    />
  );
}

type AppearProps = Omit<
  ComponentProps<typeof m.div>,
  "initial" | "animate" | "exit" | "transition"
> & {
  /** `row` rises 6px; `overlay` (messages, menus, dialogs) rises 8px. */
  rise?: "row" | "overlay";
  /** Place in a cascade: later items start a stagger step after earlier ones. */
  index?: number;
};

/**
 * Fades up from a soft blur and settles into place, then leaves faster, fading
 * to a slight blur. Render it inside `Presence` to animate the leaving.
 */
export function Appear({
  rise: kind = "row",
  index = 0,
  variants,
  ...props
}: AppearProps) {
  const delay = staggerDelay(index);
  const normalExit = {
    opacity: 0,
    filter: `blur(${blur("out")}px)`,
    transition: exitTransition(),
  };
  return (
    <m.div
      data-slot="appear"
      initial={{
        opacity: 0,
        y: rise(kind),
        filter: `blur(${blur("in")}px)`,
      }}
      animate={{
        opacity: 1,
        y: 0,
        filter: "blur(0px)",
        // Once settled, drop the filter itself: a resting blur(0px) still keeps
        // a compositing layer on every row of a long list.
        transitionEnd: { filter: "none" },
        // The stagger waits inside each property's own transition: Motion reads
        // a sibling `delay` for none of them once `default` is present.
        transition: {
          default: { ...enterTransition(), delay },
          y: { ...spring("smooth"), delay },
        },
      }}
      exit={EXIT_VARIANT}
      variants={{
        ...variants,
        [EXIT_VARIANT]: (custom: unknown) =>
          custom === INSTANT_EXIT ? {} : normalExit,
      }}
      {...props}
    />
  );
}

/**
 * The highlight that travels between items (sidebar, tabs, menus, palette).
 * Render it inside whichever item is active, with one `id` per group; it glides
 * from the previous item. The item needs `position: relative`; give the
 * highlight its fill with `className`.
 *
 * Isolate the container of the items (`isolation: isolate`), never each item.
 * The highlight is `z-index: -1`: in an isolated item it would paint above
 * every earlier item it passes while travelling down, and blank their labels.
 * In one isolated container it sits under all of them. Rows then must not paint
 * their own background over it.
 */
export function Glide({ id, className }: { id: string; className?: string }) {
  return (
    <m.span
      data-slot="glide"
      aria-hidden="true"
      layoutId={id}
      transition={spring("glide")}
      className={cn("ui-glide", className)}
    />
  );
}

/**
 * Text that changes in place: the old words fade out while the new fade in.
 * It may hold emphasis (`<b>`), and changes when its words do.
 * `delay` (seconds) holds the new words back, for something else to arrive
 * first. Under reduced motion or a held key the words just change, in one
 * frame: there is no exit to wait for and no entrance to start from blank.
 * Put it inside `MotionProvider`.
 */
export function CrossfadeText({
  children,
  className,
  delay = 0,
}: {
  children: ReactNode;
  className?: string;
  delay?: number;
}) {
  const instant = enterTransition().duration === 0;
  const words = wordsOf(children);
  return (
    <span data-slot="crossfade" className={cn("ui-crossfade", className)}>
      {instant ? (
        <span key={words}>{children}</span>
      ) : (
        <AnimatePresence initial={false}>
          <m.span
            key={words}
            initial={{ opacity: 0 }}
            animate={{
              opacity: 1,
              transition: { ...enterTransition(), delay },
            }}
            exit={{ opacity: 0, transition: exitTransition() }}
          >
            {children}
          </m.span>
        </AnimatePresence>
      )}
    </span>
  );
}

/**
 * Height that opens and closes on the smooth spring (rows 0fr to 1fr). Closed
 * content stays mounted but inert, out of reach and out of the accessibility
 * tree.
 */
export function Expand({
  id,
  open,
  className,
  children,
}: {
  id?: string;
  open: boolean;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      id={id}
      data-slot="expand"
      data-open={open}
      inert={!open}
      className={cn("ui-expand", className)}
    >
      <div className="ui-expand-body">{children}</div>
    </div>
  );
}

/**
 * The `--hover` fill that fades out behind what just arrived: a moved row, a
 * followed link. Renders nothing until `at` is set and plays again whenever
 * `at` changes (pass a counter or a timestamp). Place it in an element with
 * `position: relative; isolation: isolate`.
 */
export function Arrival({ at }: { at?: string | number }) {
  if (at === undefined) return null;
  return (
    <span
      key={at}
      data-slot="arrival"
      aria-hidden="true"
      className="ui-arrival"
    />
  );
}

/**
 * An SVG path drawn along its length when it mounts: a check, a connector.
 * Remount it (`key`) to draw again. Set `stroke` and `fill="none"` as usual.
 */
export function DrawnPath({ className, ...props }: ComponentProps<"path">) {
  return (
    <path
      data-slot="drawn-path"
      pathLength={1}
      className={cn("ui-drawn", className)}
      {...props}
    />
  );
}

/** The words of what is shown, without its elements. */
const wordsOf = (shown: ReactNode): string =>
  Children.toArray(shown)
    .map((part) =>
      isValidElement<{ children?: ReactNode }>(part)
        ? wordsOf(part.props.children)
        : String(part),
    )
    .join("");

/** A soft light passing over words, for the step that is live: "Working". */
export function Shimmer({
  className,
  children,
  ...props
}: ComponentProps<"span">) {
  return (
    <span
      data-slot="shimmer"
      className={cn("ui-shimmer", className)}
      {...props}
    >
      {children}
      {/* The lit words are drawn from an attribute: in the page they are read, found and copied once. */}
      <span
        className="ui-shimmer-window"
        data-words={wordsOf(children)}
        aria-hidden="true"
      />
    </span>
  );
}
