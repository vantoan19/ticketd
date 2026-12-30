import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Step, Steps } from "@/components/ui/steps";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import type { PluginSignInChoice } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { skip, useRead } from "@/lib/workspace-reads";
import { programSourceSignInsRead } from "./connector-reads";
import { PluginProgramWarning } from "./PluginFolderContents";
import { ConnectorConnectionMarks } from "./PluginsPicture";

const LINEAR_KEY_SETTINGS = "https://linear.app/settings/account/security";

type ConnectorAction = "connect" | "disconnect";

type BrowserStep =
  | { stage: "checking" | "preparing" | "failed" }
  | { stage: "ready" | "opening" | "waiting"; host: string }
  | { stage: "connected"; connector: PluginConnector };

type BrowserRun = { attemptId?: string; cancellation?: Promise<boolean> };

const browserKeychainCopy =
  "The sign-in stays in this computer’s keychain. On Linux without a keychain, it lasts until ticketd closes. It never syncs and agents never see it.";

const keychainCopy =
  "The key stays in this computer’s keychain. On Linux without a keychain, it lasts until ticketd closes. The key never syncs and agents never see it.";

export function ConnectorDialog({
  action,
  connector,
  open,
  returnFocus,
  onClose,
  onExitComplete,
  onSaved,
}: {
  action: ConnectorAction;
  connector: PluginConnector;
  open: boolean;
  returnFocus: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onExitComplete: () => void;
  onSaved: (updated: PluginConnector) => void;
}) {
  const keyId = useId();
  const failureId = useId();
  const keyInput = useRef<HTMLInputElement>(null);
  const firstFolderInput = useRef<HTMLInputElement>(null);
  const fieldsInput = useRef<HTMLDivElement>(null);
  const consent = useRef<HTMLUListElement>(null);
  const primaryButton = useRef<HTMLButtonElement>(null);
  const failureMessage = useRef<HTMLDivElement>(null);
  const inFlight = useRef(false);
  const [hasKey, setHasKey] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [browserStep, setBrowserStep] = useState<BrowserStep | null>(null);
  const browserRun = useRef<BrowserRun | null>(null);
  const connecting = action === "connect";
  const folderConnector = Boolean(connector.plugin_name);
  const connectsLocalProgram =
    connecting && folderConnector && Boolean(connector.program);
  const localProgramPending = connectsLocalProgram && busy;
  const canShareSource = Boolean(connector.program) && connecting && open;
  const {
    value: sourceChoices = [],
    failure: sourceFailure,
    retry: retrySources,
  } = useRead(programSourceSignInsRead, canShareSource ? connector.id : skip);
  const [selectedSource, setSelectedSource] = useState<PluginSignInChoice>();
  const sharedSource =
    selectedSource &&
    sourceChoices.find(
      (source) =>
        source.id === selectedSource.id &&
        source.revision === selectedSource.revision &&
        source.approval === selectedSource.approval,
    );
  const fields = connector.sign_in_fields ?? [];
  const needsValues = folderConnector ? fields.length > 0 : true;
  const noSecret = folderConnector && !fields.some((field) => field.secret);
  const hostedWithoutFields =
    folderConnector && !connector.program && !needsValues;
  const browserOnly =
    connecting && !folderConnector && connector.sign_in === "browser";
  const canChooseBrowser =
    connecting &&
    !folderConnector &&
    connector.sign_in === "browser_or_api_key";
  const showsKey = !browserOnly && !browserStep;
  const browserStage = browserStep?.stage;
  const showsBrowser =
    folderConnector &&
    ((browserStep !== null && browserStage !== "checking") ||
      connector.uses_browser);

  useEffect(
    () => () => {
      const run = browserRun.current;
      browserRun.current = null;
      if (run?.attemptId) {
        void pluginsClient.cancelBrowser(run.attemptId).catch(() => undefined);
      }
    },
    [],
  );

  useLayoutEffect(() => {
    if (browserStage === "ready") {
      const active = document.activeElement;
      if (
        active === document.body ||
        active?.getAttribute("role") === "dialog"
      ) {
        primaryButton.current?.focus({ preventScroll: true });
      }
    } else if (browserStage === "failed") {
      failureMessage.current?.focus({ preventScroll: true });
    } else if (browserStage === "waiting" || browserStage === "connected") {
      consent.current?.focus({ preventScroll: true });
    }
  }, [browserStage]);
  const reconnecting = connector.status === "sign_in_again";
  const keyRefused =
    failure?.code === "sign_in_refused" || failure?.code === "invalid_key";
  const connectLabel = reconnecting ? "Sign in again" : "Connect";

  useLayoutEffect(() => {
    if (!failure) return;
    const field =
      folderConnector && !sharedSource
        ? (fieldsInput.current?.querySelector<HTMLInputElement>(
            'input[type="password"]',
          ) ?? firstFolderInput.current)
        : keyInput.current;
    field?.focus({ preventScroll: true });
    field?.scrollIntoView?.({ block: "nearest" });
  }, [failure, folderConnector, sharedSource]);

  async function submit() {
    if (inFlight.current || browserRun.current) return;
    const key = keyInput.current?.value.trim() ?? "";
    const values =
      folderConnector && connecting
        ? Object.fromEntries(
            Array.from(
              fieldsInput.current?.querySelectorAll("input") ?? [],
              (input) => [input.name, input.value],
            ),
          )
        : {};
    if (
      connecting &&
      !sharedSource &&
      (folderConnector
        ? Object.values(values).some((value) => !value.trim())
        : !key)
    )
      return;

    const run: BrowserRun | null =
      connecting && folderConnector && !sharedSource ? {} : null;
    if (run) browserRun.current = run;
    if (connecting && hostedWithoutFields) {
      setBrowserStep({ stage: "checking" });
    }
    inFlight.current = true;
    setBusy(true);
    setFailure(null);
    if (keyInput.current) keyInput.current.value = "";
    fieldsInput.current
      ?.querySelectorAll("input[type=password]")
      .forEach((input) => {
        if (input instanceof HTMLInputElement) input.value = "";
      });
    if (!folderConnector || !noSecret) setHasKey(false);
    try {
      const updated = connecting
        ? folderConnector
          ? sharedSource
            ? await pluginsClient.shareProgramSourceSignIn(
                connector.id,
                sharedSource,
              )
            : await pluginsClient.connectFolder(connector.id, values)
          : await pluginsClient.connect(connector.id, key)
        : await pluginsClient.disconnect(connector.id);
      if ("attempt_id" in updated) {
        if (!run || browserRun.current !== run) {
          await pluginsClient.cancelBrowser(updated.attempt_id);
          return;
        }
        run.attemptId = updated.attempt_id;
        setBrowserStep({ stage: "ready", host: updated.host });
      } else if (!run || browserRun.current === run) {
        onSaved(updated);
      }
    } catch (reason) {
      if (run && browserRun.current !== run) return;
      const described = describeFailure(reason, `${action} ${connector.name}`);
      if (folderConnector) {
        if (
          hostedWithoutFields &&
          (browserStage === "failed" ||
            connector.uses_browser ||
            described.code.startsWith("browser_"))
        ) {
          setBrowserStep({ stage: "failed" });
          showBrowserFailure(reason);
          return;
        }
        setBrowserStep(null);
        setFailure({ ...described, details: described.sentence });
        return;
      }
      setFailure({
        ...described,
        title:
          described.code === "sign_in_refused"
            ? `${connector.name} refused this key`
            : described.title,
        sentence:
          described.code === "sign_in_refused"
            ? "Check that it has Read and Write, or create a new one. Nothing was saved."
            : described.sentence,
        details: key
          ? described.details.replaceAll(key, "[redacted]")
          : described.details,
      });
    } finally {
      if (run && browserRun.current === run && !run.attemptId) {
        browserRun.current = null;
      }
      inFlight.current = false;
      setBusy(false);
    }
  }

  function showBrowserFailure(reason: unknown) {
    const described = describeFailure(reason, `sign in to ${connector.name}`);
    const insecurePage =
      !canChooseBrowser && described.code === "browser_insecure_page";
    const sentence = insecurePage
      ? "The service didn’t provide a secure sign-in page. Try again."
      : described.sentence;
    setFailure({
      ...described,
      sentence,
      details: sentence,
      action: insecurePage ? "retry" : described.action,
    });
  }

  async function prepareBrowser() {
    if (browserRun.current) return;
    const run: BrowserRun = {};
    browserRun.current = run;
    if (keyInput.current) keyInput.current.value = "";
    setHasKey(false);
    setBrowserStep({ stage: "preparing" });
    setFailure(null);
    try {
      const prompt = await pluginsClient.prepareBrowser(connector.id);
      if (browserRun.current !== run) {
        await pluginsClient.cancelBrowser(prompt.attempt_id);
        return;
      }
      run.attemptId = prompt.attempt_id;
      setBrowserStep({ stage: "ready", host: prompt.host });
    } catch (reason) {
      if (browserRun.current !== run) return;
      browserRun.current = null;
      setBrowserStep({ stage: "failed" });
      showBrowserFailure(reason);
    }
  }

  async function continueInBrowser() {
    const run = browserRun.current;
    if (!run?.attemptId || browserStep?.stage !== "ready") return;
    const { attemptId } = run;
    const { host } = browserStep;
    setBrowserStep({ stage: "opening", host });
    setFailure(null);
    try {
      await pluginsClient.openBrowser(attemptId);
    } catch (reason) {
      if (browserRun.current !== run) return;
      const error = describeFailure(
        reason,
        `open ${connector.name} in your browser`,
      );
      if (error.code === "browser_open_failed") {
        setBrowserStep({ stage: "ready", host });
      } else {
        browserRun.current = null;
        setBrowserStep({ stage: "failed" });
        void pluginsClient.cancelBrowser(attemptId).catch(() => undefined);
      }
      showBrowserFailure(reason);
      return;
    }
    if (browserRun.current !== run) return;
    setBrowserStep({ stage: "waiting", host });
    try {
      const updated = await pluginsClient.finishBrowser(attemptId);
      if (browserRun.current !== run) return;
      setBrowserStep({ stage: "connected", connector: updated });
    } catch (reason) {
      if (browserRun.current !== run) return;
      const failure = describeFailure(reason, `sign in to ${connector.name}`);
      if (
        failure.code === "browser_sign_in_cancelled" &&
        (await run.cancellation?.catch(() => false))
      ) {
        return;
      }
      if (browserRun.current !== run) return;
      setBrowserStep({ stage: "failed" });
      showBrowserFailure(reason);
    } finally {
      if (browserRun.current === run) browserRun.current = null;
    }
  }

  async function openAgain() {
    const run = browserRun.current;
    if (!run?.attemptId) return;
    setFailure(null);
    try {
      await pluginsClient.openBrowser(run.attemptId);
    } catch (reason) {
      if (browserRun.current === run) showBrowserFailure(reason);
    }
  }

  async function leaveBrowser(useKey: boolean) {
    const run = browserRun.current;
    if (run?.cancellation) return;
    try {
      if (run?.attemptId) {
        run.cancellation = pluginsClient.cancelBrowser(run.attemptId);
        const cancelled = await run.cancellation;
        // A finished grant may have reached the binding transaction while
        // the dialog was closing. Let its result finish updating the page.
        if (!cancelled && browserStage === "waiting") {
          delete run.cancellation;
          return;
        }
      }
    } catch (reason) {
      if (run) delete run.cancellation;
      if (browserRun.current === run) showBrowserFailure(reason);
      return;
    }
    if (browserRun.current !== run) return;
    browserRun.current = null;
    if (useKey) {
      setBrowserStep(null);
      setFailure(null);
      requestAnimationFrame(() => keyInput.current?.focus());
    } else {
      onClose();
    }
  }

  const browserHost =
    browserStep && "host" in browserStep ? browserStep.host : null;
  const browserWaiting = browserStage === "waiting";
  const browserConnected = browserStage === "connected";
  const browserTitle = browserWaiting
    ? `Waiting for ${connector.name}`
    : browserConnected
      ? `Connected to ${connector.name}`
      : `${connectLabel} ${reconnecting ? "to " : ""}${connector.name}`;
  const browserPrimary =
    browserStage === "ready"
      ? "Continue in browser"
      : browserStage === "failed" && failure?.action !== "choose_another"
        ? "Try again"
        : null;
  const browserFooter = browserWaiting ? (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      onClick={() => void openAgain()}
    >
      Open again <DesktopIcon name="ExternalLink" size={14} />
    </Button>
  ) : canChooseBrowser && !browserConnected && browserStage !== "opening" ? (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      onClick={() => void leaveBrowser(true)}
    >
      Use an API key
    </Button>
  ) : null;

  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (next) return;
        if (browserStep?.stage === "connected") {
          onSaved(browserStep.connector);
        } else if (browserStep) {
          void leaveBrowser(false);
        } else if (!inFlight.current) {
          onClose();
        }
      }}
      onExitComplete={onExitComplete}
      returnFocus={returnFocus}
      title={connecting ? browserTitle : `Disconnect ${connector.name}?`}
      description={
        connecting
          ? browserWaiting
            ? "Allow ticketd in the browser window that opened."
            : browserStep?.stage === "connected"
              ? browserStep.connector.status === "session_only"
                ? "This sign-in lasts until ticketd closes."
                : undefined
              : browserHost && (
                  <>
                    You sign in at <strong>{browserHost}</strong>. You can
                    disconnect any time.
                  </>
                )
          : connector.uses_browser
            ? `This disconnects the service on this computer. You can also remove ticketd in your ${connector.name} account’s connected app settings.`
            : folderConnector && noSecret
              ? "This disconnects the service on this computer and forgets its tool choices."
              : folderConnector
                ? "This removes the service’s saved sign-in and tool choices from this computer."
                : connector.status === "unavailable" ||
                    connector.status === "keychain_locked"
                  ? "This disconnects the service now. ticketd removes the saved key when this computer’s keychain is available."
                  : connector.id === "linear"
                    ? "Agents can’t use Linear anymore, and their tool choices are forgotten. Tickets from Linear keep coming in."
                    : "This removes the connector’s sign-in from this computer. The API key stays active at the service."
      }
      size={connecting ? "md" : "sm"}
      primaryRef={primaryButton}
      primaryLabel={
        localProgramPending
          ? "Connecting…"
          : browserStage === "checking"
            ? connectLabel
            : browserStep
              ? browserPrimary
              : browserOnly
                ? "Use your browser"
                : connecting
                  ? connectLabel
                  : "Disconnect"
      }
      primaryIcon={
        browserStage === "ready" ? (
          <DesktopIcon name="ExternalLink" size={14} />
        ) : undefined
      }
      primaryVariant={connecting ? "default" : "destructive"}
      onKeyDownCapture={(event) => {
        if (
          browserStage === "ready" &&
          event.repeat &&
          event.key === "Enter" &&
          event.target === primaryButton.current
        ) {
          event.preventDefault();
        }
      }}
      blockedReason={
        connecting &&
        !localProgramPending &&
        showsKey &&
        needsValues &&
        !hasKey &&
        !sharedSource
          ? folderConnector
            ? "Fill in the connection fields to connect."
            : "Paste an API key to connect."
          : null
      }
      onSubmit={() => {
        if (browserStage === "ready") void continueInBrowser();
        else if (browserStage === "failed" || (browserOnly && !browserStep)) {
          if (folderConnector) void submit();
          else void prepareBrowser();
        } else if (!browserStep) void submit();
      }}
      busy={busy}
      footerNote={
        connectsLocalProgram && (
          <span role="status">
            {localProgramPending
              ? "Waiting for the local program to respond."
              : ""}
          </span>
        )
      }
      cancelLabel={browserConnected ? "Close" : "Cancel"}
      showClose={!browserConnected}
      footerLeading={
        browserStep
          ? browserFooter
          : canChooseBrowser && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void prepareBrowser()}
              >
                Use your browser
              </Button>
            )
      }
      initialFocus={
        browserOnly || (connecting && hostedWithoutFields)
          ? "primary"
          : connecting && needsValues
            ? folderConnector
              ? firstFolderInput
              : keyInput
            : "cancel"
      }
      error={
        failure && (
          <div
            id={failureId}
            ref={failureMessage}
            tabIndex={browserStage === "failed" ? -1 : undefined}
          >
            <FailureAlert size="compact" failure={failure} />
          </div>
        )
      }
    >
      {connecting && folderConnector && (
        <>
          <p className="text-sm text-muted-foreground">
            Comes with {connector.plugin_display_name ?? connector.plugin_name}
          </p>
          {connector.host && (
            <p className="break-all text-sm">Connects to {connector.host}</p>
          )}
          {!showsBrowser && (
            <ConnectionDisclosure
              connector={connector}
              opens="What the connection opens"
              storageHeading={
                noSecret ? "Where the settings stay" : "Where the sign-in stays"
              }
              storage={
                noSecret
                  ? needsValues
                    ? "Connection settings stay on this computer."
                    : hostedWithoutFields
                      ? "If the service asks you to sign in, the sign-in stays on this computer."
                      : "No sign-in is required."
                  : "Secret values stay in this computer’s keychain. On Linux without a keychain, they last until ticketd closes."
              }
            />
          )}
          {connector.program && (
            <PluginProgramWarning programs={[connector.program]} />
          )}
          {sourceFailure && (
            <FailureAlert
              size="compact"
              failure={sourceFailure}
              onRetry={retrySources}
            />
          )}
          {sourceChoices.length > 0 && (
            <div className="flex flex-col gap-2">
              <label
                className="text-sm font-medium"
                htmlFor={`${keyId}-choice`}
              >
                Sign-in
              </label>
              <Select
                value={sharedSource?.id ?? "new"}
                disabled={busy}
                onValueChange={(id) => {
                  setSelectedSource(
                    sourceChoices.find((source) => source.id === id),
                  );
                  setFailure(null);
                }}
              >
                <SelectTrigger id={`${keyId}-choice`} size="sm">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="new">Enter a new sign-in</SelectItem>
                  {sourceChoices.map((source) => (
                    <SelectItem key={source.id} value={source.id}>
                      {source.name} · {source.account}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              {sharedSource && (
                <p className="text-sm text-muted-foreground">
                  Agents will use your saved ticket source sign-in for{" "}
                  {sharedSource.account}.
                </p>
              )}
            </div>
          )}
          {needsValues && !browserStep && (
            <div
              ref={fieldsInput}
              hidden={Boolean(sharedSource)}
              onChange={() => {
                const inputs = [
                  ...(fieldsInput.current?.querySelectorAll("input") ?? []),
                ];
                setHasKey(inputs.every((input) => Boolean(input.value.trim())));
                setFailure(null);
              }}
            >
              <Steps variant="settings" label={`Connect ${connector.name}`}>
                {fields.map((field, index) => {
                  const id = `${keyId}-${index}`;
                  const helpId = `${id}-help`;
                  return (
                    <Step
                      key={field.key}
                      title={<label htmlFor={id}>{field.title}</label>}
                      description={
                        field.help && <span id={helpId}>{field.help}</span>
                      }
                    >
                      <Input
                        ref={index === 0 ? firstFolderInput : undefined}
                        className="scroll-my-2"
                        id={id}
                        name={field.key}
                        type={field.secret ? "password" : "text"}
                        autoComplete="off"
                        spellCheck={false}
                        readOnly={busy}
                        onFocus={(event) =>
                          event.currentTarget.scrollIntoView?.({
                            block: "nearest",
                          })
                        }
                        aria-describedby={field.help ? helpId : undefined}
                      />
                    </Step>
                  );
                })}
              </Steps>
            </div>
          )}
        </>
      )}
      {connecting && browserStage === "checking" && (
        <p className="text-sm text-muted-foreground" role="status">
          Checking the connection…
        </p>
      )}
      {connecting && (!folderConnector || showsBrowser) && (
        <>
          <ConnectorConnectionMarks
            connectorId={connector.id}
            state={
              browserConnected
                ? "on"
                : browserWaiting
                  ? "out"
                  : browserStage === "failed" || (showsKey && keyRefused)
                    ? "broken"
                    : "off"
            }
          />
          {(browserStage === "preparing" || browserStage === "opening") && (
            <p className="text-sm text-muted-foreground" role="status">
              {browserStage === "preparing"
                ? "Finding the sign-in page…"
                : "Opening your browser…"}
            </p>
          )}
          <ConnectionDisclosure
            connector={connector}
            consentRef={consent}
            browser={showsBrowser}
            opens={
              showsKey && !folderConnector
                ? "What your key opens"
                : "What your sign-in opens"
            }
            storageHeading={
              showsKey && !folderConnector
                ? "Where the key stays"
                : "Where the sign-in stays"
            }
            storage={
              showsKey && !folderConnector ? keychainCopy : browserKeychainCopy
            }
          />
          {showsKey && !folderConnector && (
            <Steps variant="settings" label={`Connect ${connector.name}`}>
              <Step
                title={`Create an API key in ${connector.name}`}
                description="Give it Read and Write access for the teams you pick."
                action={
                  <Button
                    type="button"
                    variant="link"
                    size="inline"
                    onClick={() => {
                      void workspaceClient
                        .openLink(LINEAR_KEY_SETTINGS)
                        .catch((reason: unknown) =>
                          setFailure(
                            describeFailure(reason, "open Linear settings"),
                          ),
                        );
                    }}
                  >
                    Open Linear <DesktopIcon name="ExternalLink" size={14} />
                  </Button>
                }
              />
              <Step title={<label htmlFor={keyId}>Paste the key here</label>}>
                <Input
                  ref={keyInput}
                  className="scroll-my-2"
                  id={keyId}
                  type="password"
                  autoComplete="off"
                  spellCheck={false}
                  aria-describedby={failure ? failureId : undefined}
                  aria-invalid={keyRefused || undefined}
                  readOnly={busy}
                  onFocus={(event) =>
                    event.currentTarget.scrollIntoView?.({ block: "nearest" })
                  }
                  onChange={(event) => {
                    setHasKey(Boolean(event.currentTarget.value.trim()));
                    setFailure(null);
                  }}
                />
              </Step>
            </Steps>
          )}
        </>
      )}
    </DialogShell>
  );
}

function ConnectionDisclosure({
  connector,
  consentRef,
  browser = false,
  opens,
  storageHeading,
  storage,
}: {
  connector: PluginConnector;
  consentRef?: RefObject<HTMLUListElement | null>;
  browser?: boolean;
  opens: string;
  storageHeading: string;
  storage: string;
}) {
  const hosted = connector.plugin_name && !connector.program;
  const retainsToolChoices =
    !connector.plugin_name && connector.status === "sign_in_again";
  let asks = connector.asks;
  if (connector.status === "sign_in_again") {
    if (hosted && (connector.uses_browser || browser)) {
      asks +=
        " Signing in again clears tool approvals and Automation approvals on this computer.";
    } else if (hosted) {
      asks +=
        " If the service asks you to sign in through your browser, signing in clears tool approvals and Automation approvals on this computer.";
    } else if (!retainsToolChoices) {
      asks += " Signing in again keeps your tool choices.";
    }
  }
  return (
    <ul
      ref={consentRef}
      className="plugins-consent"
      aria-label="Before you connect"
      role="list"
      tabIndex={-1}
    >
      <Disclosure icon="Shield" heading={opens}>
        {connector.opens}
      </Disclosure>
      <Disclosure
        icon="Eye"
        heading={retainsToolChoices ? "Read tools" : "Agents can read"}
      >
        {connector.reads}
      </Disclosure>
      {retainsToolChoices ? (
        <RetainedToolChoices />
      ) : (
        <Disclosure icon="CircleDot" heading="Agents ask first">
          {asks}
        </Disclosure>
      )}
      <Disclosure icon="Lock" heading={storageHeading}>
        {storage}
      </Disclosure>
    </ul>
  );
}

export function RetainedToolChoices() {
  return (
    <Disclosure icon="CircleDot" heading="Your tool choices stay in effect">
      Your Allow, Ask and Block choices still apply to unchanged tools. New and
      changed tools stay blocked until you choose.
    </Disclosure>
  );
}

export function Disclosure({
  icon,
  heading,
  children,
}: {
  icon: DesktopIconName;
  heading: string;
  children: ReactNode;
}) {
  return (
    <li>
      <DesktopIcon name={icon} size={16} />
      <div className="min-w-0 wrap-anywhere">
        <strong className="block text-sm font-medium">{heading}</strong>
        <div className="text-xs text-muted-foreground">{children}</div>
      </div>
    </li>
  );
}
