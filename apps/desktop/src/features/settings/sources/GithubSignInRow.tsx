import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ArrowUpRight, Copy, UserRound } from "@/features/settings/icons";
import { Button } from "@/components/ui/button";
import { StatusLabel } from "@/components/ui/status-label";
import {
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import {
  cancelGithubSignIn,
  signInGithub,
  type GithubHost,
} from "@/lib/api/github";
import { failureText } from "@/lib/api/describe-failure";
import { writeClipboard } from "@/lib/clipboard";

export function GithubSignInRow({
  host,
  onChanged,
  onCheck,
  cancelLabel = "Cancel",
  focusRecovery = false,
}: {
  host: GithubHost;
  onChanged: (host?: GithubHost) => void;
  onCheck: () => void;
  cancelLabel?: string;
  focusRecovery?: boolean;
}) {
  const [pending, setPending] = useState<{
    code: string;
    canceled: boolean;
  } | null>(null);
  const [message, setMessage] = useState("");
  const [copyFeedback, setCopyFeedback] = useState("");
  const run = useRef<{ canceled: boolean } | null>(null);
  const recovery = useRef<HTMLButtonElement>(null);
  const status = useRef<HTMLSpanElement>(null);
  const startedWithFocus = useRef(false);
  const focusedRecovery = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (!focusRecovery) {
      focusedRecovery.current = null;
      return;
    }
    const previous = focusedRecovery.current;
    if (
      previous &&
      document.activeElement !== previous &&
      document.activeElement !== document.body
    )
      return;
    const control = recovery.current ?? status.current;
    control?.focus();
    focusedRecovery.current = control;
  }, [focusRecovery, host.state]);
  useLayoutEffect(() => {
    if (!startedWithFocus.current) return;
    if (document.activeElement === document.body)
      (recovery.current ?? status.current)?.focus({ preventScroll: true });
    if (!pending) startedWithFocus.current = false;
  }, [pending, host.state]);
  useEffect(
    () => () => {
      if (!run.current) return;
      run.current.canceled = true;
      run.current = null;
      void cancelGithubSignIn(host.host).catch(() => {});
    },
    [host.host],
  );

  async function signIn() {
    if (run.current) return;
    const operation = { canceled: false };
    run.current = operation;
    startedWithFocus.current = document.activeElement === recovery.current;
    setPending({ code: "", canceled: false });
    setMessage("");
    setCopyFeedback("");
    let verified: GithubHost | undefined;
    try {
      verified = await signInGithub(host.host, (code) => {
        if (run.current === operation && !operation.canceled)
          setPending({ code, canceled: false });
      });
    } catch (reason) {
      if (run.current === operation && !operation.canceled)
        setMessage(failureText(reason, "sign in to GitHub"));
    } finally {
      if (run.current === operation) {
        run.current = null;
        setPending(null);
        onChanged(verified);
      }
    }
  }

  async function cancel() {
    const operation = run.current;
    if (!operation) return;
    operation.canceled = true;
    setPending({ code: "", canceled: true });
    try {
      await cancelGithubSignIn(host.host);
    } catch (reason) {
      if (run.current === operation) {
        operation.canceled = false;
        setMessage(failureText(reason, "cancel GitHub sign-in"));
        setPending(pending);
      }
    }
  }

  const connected = host.state === "connected";
  const readinessMessage = connected ? null : host.message?.trim();
  const label = {
    connected: `Signed in as ${host.login ?? host.host}`,
    not_installed: "Not installed",
    not_signed_in: "Not signed in",
    unavailable: "Unavailable",
  }[host.state];
  return (
    <SettingsRow
      leading={
        <SettingsRowTile>
          <UserRound size={18} />
        </SettingsRowTile>
      }
      title={
        pending ? (
          <span role="status">
            {pending.canceled ? "Canceling…" : "Signing in…"}
          </span>
        ) : (
          <span ref={status} tabIndex={-1}>
            <StatusLabel tone={connected ? "positive" : "attention"}>
              {label}
            </StatusLabel>
          </span>
        )
      }
      description={
        <>
          {pending ? (
            <span role="status">
              {pending.code ? (
                <>
                  Enter{" "}
                  <code className="github-device-code font-mono">
                    {pending.code}
                  </code>{" "}
                  in your browser to sign in to {host.host}.
                </>
              ) : (
                `Waiting for GitHub to open ${host.host} in your browser.`
              )}
              {copyFeedback && <span> {copyFeedback}</span>}
            </span>
          ) : (
            {
              connected: `Active GitHub CLI login for ${host.host}.`,
              not_installed: `Install the GitHub CLI to sign in for ${host.host}.`,
              not_signed_in: `GitHub CLI sign-in for ${host.host}.`,
              unavailable: `Couldn’t check the GitHub CLI for ${host.host}.`,
            }[host.state]
          )}
          {!pending && readinessMessage && <div>{readinessMessage}</div>}
          {message && <div role="status">{message}</div>}
        </>
      }
      trailing={
        pending ? (
          <>
            {pending.code && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => {
                  void writeClipboard(pending.code).then((error) =>
                    setCopyFeedback(
                      error
                        ? `Could not copy the code because ${error}.`
                        : "Code copied.",
                    ),
                  );
                }}
              >
                Copy code <Copy data-icon="inline-end" />
              </Button>
            )}
            <Button
              ref={recovery}
              type="button"
              variant="ghost"
              size="sm"
              disabled={pending.canceled}
              onClick={() => void cancel()}
            >
              {cancelLabel}
            </Button>
          </>
        ) : host.state === "not_signed_in" ? (
          <Button
            ref={recovery}
            type="button"
            size="sm"
            onClick={() => void signIn()}
          >
            Sign in
          </Button>
        ) : host.state === "not_installed" ? (
          <Button
            ref={recovery}
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              void openUrl("https://cli.github.com/").catch((reason: unknown) =>
                setMessage(failureText(reason, "open the GitHub CLI website")),
              );
            }}
          >
            Get gh <ArrowUpRight data-icon="inline-end" />
          </Button>
        ) : host.state === "unavailable" ? (
          <Button
            ref={recovery}
            type="button"
            variant="outline"
            size="sm"
            onClick={onCheck}
          >
            Check again
          </Button>
        ) : undefined
      }
    />
  );
}
