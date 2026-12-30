import {
  Component,
  lazy,
  Suspense,
  useState,
  type ComponentType,
  type ReactNode,
} from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { describeFailure } from "@/lib/api/describe-failure";

const registeredPreloads: Array<() => Promise<void>> = [];

/** Preloads every `lazyView` registered in this module graph (used by App integration tests). */
export async function preloadAllLazyViews(): Promise<void> {
  let index = 0;
  while (index < registeredPreloads.length) {
    const batch = registeredPreloads.slice(index);
    index = registeredPreloads.length;
    await Promise.all(batch.map((preload) => preload()));
  }
}

export type PreloadableView = {
  preload: (options?: { speculative?: boolean }) => Promise<void>;
  isLoaded: () => boolean;
  hasFailed: () => boolean;
};

/**
 * A view whose module loads when it first renders, or earlier through
 * `preload`. A loaded view renders at once, without suspending; until then
 * `Fallback` (or nothing) stands in its place with the same props.
 */
export function lazyView<P extends object>(
  load: () => Promise<ComponentType<P>>,
  Fallback?: ComponentType<P>,
) {
  let loaded: ComponentType<P> | undefined;
  let failed: { error: unknown } | undefined;
  let inFlight: Promise<void> | undefined;
  let inFlightSpeculative = false;
  const preload = (options?: { speculative?: boolean }) => {
    const speculative = Boolean(options?.speculative);
    if (loaded) return Promise.resolve();
    if (speculative && failed) return Promise.resolve();
    if (!inFlight) {
      if (!speculative) failed = undefined;
      inFlightSpeculative = speculative;
      inFlight = load()
        .then((view) => {
          loaded = view;
          failed = undefined;
          inFlight = undefined;
          inFlightSpeculative = false;
        })
        .catch((error: unknown) => {
          const wasSpeculative = inFlightSpeculative;
          inFlight = undefined;
          inFlightSpeculative = false;
          if (!wasSpeculative) {
            failed = {
              error:
                error === undefined ? new Error("Failed to load view") : error,
            };
          }
          throw error;
        });
    } else if (!speculative) {
      inFlightSpeculative = false;
    }
    return inFlight;
  };
  registeredPreloads.push(() => preload());
  const Pending = lazy(async () => {
    await preload();
    return { default: loaded as ComponentType<P> };
  });
  function LazyView(props: P) {
    // Chosen once: changing the component type later would reset the view.
    const [View] = useState<ComponentType<P>>(() => {
      if (loaded) return loaded;
      if (failed) {
        const failureError = failed.error;
        return function FailedView(): never {
          throw failureError;
        };
      }
      return Pending;
    });
    return (
      <LoadFailure>
        <Suspense fallback={Fallback ? <Fallback {...props} /> : null}>
          <View {...props} />
        </Suspense>
      </LoadFailure>
    );
  }
  return Object.assign(LazyView, {
    preload,
    isLoaded: () => loaded !== undefined,
    hasFailed: () => failed !== undefined,
  });
}

/** A view whose module could not load says so in its place. */
class LoadFailure extends Component<
  { children: ReactNode },
  { error: unknown }
> {
  override state = { error: undefined as unknown };

  static getDerivedStateFromError(error: unknown) {
    return { error };
  }

  override render() {
    if (this.state.error === undefined) return this.props.children;
    return (
      <FailureState
        failure={{
          ...describeFailure(this.state.error, "load this view"),
          sentence: "Quit and reopen ticketd to try again.",
        }}
      />
    );
  }
}
