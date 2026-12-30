import {
  StrictMode,
  type ComponentType,
  type Context,
  type ReactNode,
} from "react";
import { createRoot } from "react-dom/client";
import { MotionProvider } from "@/components/ui/motion";
import type { ErrorReporter } from "@/lib/error-report";
import { installWidthQueries } from "@/lib/width-queries";

export { installWidthQueries };

function renderInRoot(
  root: HTMLElement,
  errors: ErrorReporter,
  children: ReactNode,
) {
  createRoot(root, {
    // React reports an error nothing caught here instead of to the window.
    onUncaughtError(error) {
      errors.report(error);
      console.error(error);
    },
  }).render(
    <StrictMode>
      <MotionProvider>{children}</MotionProvider>
    </StrictMode>,
  );
}

export function mountComponent(
  root: HTMLElement,
  errors: ErrorReporter,
  Component: ComponentType,
) {
  renderInRoot(root, errors, <Component />);
}

export function mountScratchBrowser<P extends object>(
  root: HTMLElement,
  errors: ErrorReporter,
  ScratchBrowserApp: ComponentType<P>,
  props: P,
) {
  renderInRoot(root, errors, <ScratchBrowserApp {...props} />);
}

export function mountMainShell<ChatClient>(
  root: HTMLElement,
  errors: ErrorReporter,
  {
    App,
    DraftRecoveryProvider,
    ChatClientContext,
    chatClient,
    AppWebLinkProvider,
  }: {
    App: ComponentType;
    DraftRecoveryProvider: ComponentType<{ children: ReactNode }>;
    ChatClientContext?: Context<ChatClient>;
    chatClient?: ChatClient;
    AppWebLinkProvider?: ComponentType<{ children: ReactNode }>;
  },
) {
  let content: ReactNode = <App />;
  if (AppWebLinkProvider) {
    content = <AppWebLinkProvider>{content}</AppWebLinkProvider>;
  }
  if (ChatClientContext && chatClient !== undefined) {
    content = (
      <ChatClientContext value={chatClient}>{content}</ChatClientContext>
    );
  }
  renderInRoot(
    root,
    errors,
    <DraftRecoveryProvider>{content}</DraftRecoveryProvider>,
  );
}
