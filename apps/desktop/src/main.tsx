import "./desktop.css";
import { StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { windowClient } from "@/lib/api/window";
import { installErrorReporter } from "@/lib/error-report";
import { installWidthQueries } from "@/lib/width-queries";

const root = document.getElementById("root");
if (root === null) throw new Error("Missing application root");

// Before anything else loads, so a failure while the modules load is recorded too.
const errors = installErrorReporter();

// Detect whether this webview is the floating Quick Capture window or a scratch
// Browser window before kicking off the main window's startup watchdog or loading
// the full workspace shell.
const windowLabel =
  "__TAURI_INTERNALS__" in window
    ? (
        window as {
          __TAURI_INTERNALS__?: {
            metadata?: { currentWindow?: { label?: string } };
          };
        }
      ).__TAURI_INTERNALS__?.metadata?.currentWindow?.label
    : undefined;
const isQuickCaptureWindow = windowLabel === "quick-capture";
const isScratchBrowserWindow = windowLabel?.startsWith("scratch-browser-");

if (isQuickCaptureWindow) {
  document.documentElement.classList.add("qc-window");
  const renderQuickCaptureFailure = () => {
    root.replaceChildren();
    const wrap = document.createElement("div");
    wrap.className = "qc-root";
    wrap.style.padding = "20px";
    wrap.style.gap = "12px";
    const title = document.createElement("p");
    title.textContent = "Quick Capture couldn't load.";
    title.style.margin = "0";
    title.style.fontWeight = "600";
    const actions = document.createElement("div");
    actions.style.display = "flex";
    actions.style.gap = "8px";
    const retry = document.createElement("button");
    retry.type = "button";
    retry.textContent = "Try again";
    retry.className = "ui-button ui-button-outline h-8 px-3";
    retry.addEventListener("click", () => window.location.reload());
    const close = document.createElement("button");
    close.type = "button";
    close.textContent = "Hide";
    close.className = "ui-button ui-button-ghost h-8 px-3";
    close.addEventListener("click", () => {
      const native = (
        window as {
          __TAURI_INTERNALS__?: {
            invoke?: (cmd: string) => Promise<unknown>;
          };
        }
      ).__TAURI_INTERNALS__;
      void native?.invoke?.("quick_capture_hide");
    });
    actions.append(retry, close);
    wrap.append(title, actions);
    root.append(wrap);
  };
  try {
    const [{ QuickCaptureApp }, { MotionProvider }] = await Promise.all([
      import("@/features/quick-capture/QuickCaptureApp"),
      import("@/components/ui/motion"),
    ]);
    createRoot(root, {
      onUncaughtError(error) {
        errors.report(error);
        console.error(error);
      },
    }).render(
      <StrictMode>
        <MotionProvider>
          <QuickCaptureApp />
        </MotionProvider>
      </StrictMode>,
    );
  } catch (error) {
    errors.report(error);
    console.error(error);
    renderQuickCaptureFailure();
  }
} else if (isScratchBrowserWindow && windowLabel) {
  try {
    const [{ ScratchBrowserApp }, { MotionProvider }] = await Promise.all([
      import("@/features/tabs/browser/ScratchBrowserApp"),
      import("@/components/ui/motion"),
    ]);
    createRoot(root, {
      onUncaughtError(error) {
        errors.report(error);
        console.error(error);
      },
    }).render(
      <StrictMode>
        <MotionProvider>
          <ScratchBrowserApp
            windowLabel={windowLabel}
            initialUrl={
              new URLSearchParams(window.location.search).get("url") ?? ""
            }
            onTitleChange={(title) => void windowClient.setTitle(title)}
          />
        </MotionProvider>
      </StrictMode>,
    );
  } catch (error) {
    errors.report(error);
    console.error(error);
  }
  // Reveal even if the page failed to load, so the window is never left invisible.
  void windowClient.reveal();
} else {
  // The boot module: public/theme.js has painted the stored theme, so the window
  // shows now, while the application's modules load.
  void windowClient.show();
  // Wait for theme.js pre-reveal IPC (including workspace_needs_upgrade) alongside
  // bundle imports so React mounts knowing whether Frame 1 opened in Launch or Upgrade mode.
  const [
    { App },
    { MotionProvider },
    { ChatClientContext },
    { createHostChatClient },
    { DraftRecoveryProvider },
    { AppWebLinkProvider },
    { showAnswersByFrame },
  ] = await Promise.all([
    import("@/app/App"),
    import("@/components/ui/motion"),
    import("@/features/chats/client-core"),
    import("@/features/chats/host-client"),
    import("@/lib/draft-recovery"),
    import("@/features/tabs/browser/AppWebLinkProvider"),
    import("@/lib/workspace-reads"),
    Promise.resolve(window.ticketdThemePainted).catch(() => undefined),
  ]).catch((error: unknown) => {
    showStartupFailure();
    throw error;
  });
  void windowClient.booted();
  showAnswersByFrame();
  // The large panes' breakpoints, measured instead of container-queried (dialogs
  // portal outside the root, so the whole body).
  installWidthQueries(document.body);
  const applicationRoot = createRoot(root, {
    // React reports an error nothing caught here instead of to the window.
    onUncaughtError(error) {
      errors.report(error);
      console.error(error);
    },
  });

  /** Every way the app starts renders inside the one motion provider. */
  const render = (children: ReactNode) => {
    applicationRoot.render(
      <StrictMode>
        <MotionProvider>{children}</MotionProvider>
      </StrictMode>,
    );
  };

  if (import.meta.env.DEV && window.location.hash === "#plate-prototype") {
    void import("@/features/markdown/PlatePrototype").then(
      ({ PlatePrototype }) => render(<PlatePrototype />),
    );
  } else if (import.meta.env.DEV && window.location.hash === "#chat-fixtures") {
    // The Chat screens over in-memory fixtures; no harness is started.
    void Promise.all([
      import("@/features/chats/fixtures"),
      import("@/features/chats/client-core"),
    ]).then(([{ fixtureChatClient }, { ChatClientContext }]) => {
      render(
        <DraftRecoveryProvider>
          <ChatClientContext value={fixtureChatClient()}>
            <App />
          </ChatClientContext>
        </DraftRecoveryProvider>,
      );
    });
  } else if ("__TAURI_INTERNALS__" in window) {
    // Inside the desktop shell the backend owns Chat; elsewhere Chat reads as off.
    render(
      <DraftRecoveryProvider>
        <ChatClientContext value={createHostChatClient()}>
          <AppWebLinkProvider>
            <App />
          </AppWebLinkProvider>
        </ChatClientContext>
      </DraftRecoveryProvider>,
    );
  } else {
    render(
      <DraftRecoveryProvider>
        <App />
      </DraftRecoveryProvider>,
    );
  }
}

/** The page the native watchdog would show; React has not replaced it yet. */
function showStartupFailure() {
  const script = document.createElement("script");
  script.src = "/startup-fallback.js";
  document.head.append(script);
}
