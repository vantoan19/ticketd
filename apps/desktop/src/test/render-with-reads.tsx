import { render, type RenderOptions } from "@testing-library/react";
import type { ReactElement } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";

/** Standalone renderer tests use the same read cache as the desktop root. */
export function renderWithReads(view: ReactElement, options?: RenderOptions) {
  const Wrapper = options?.wrapper;
  return render(view, {
    ...options,
    wrapper: ({ children }) => (
      <TestReads>
        {Wrapper ? <Wrapper>{children}</Wrapper> : children}
      </TestReads>
    ),
  });
}
