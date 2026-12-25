import type { Context, ReactNode } from "react";
import { useSteady } from "@/lib/steady";

/** Hands a function down without redrawing everything that can call it each time it is made anew. */
export function SteadyProvider<Args extends unknown[], Result>({
  context,
  value,
  children,
}: {
  context: Context<((...args: Args) => Result) | null>;
  value: (...args: Args) => Result;
  children: ReactNode;
}) {
  const Provider = context.Provider;
  return <Provider value={useSteady(value)}>{children}</Provider>;
}
