import "@/features/settings/sources/github-login.css";
import { useEffect, useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { SettingsRow } from "@/features/settings/layout/SettingsList";
import {
  setGithubProjectLogin,
  type GithubProjectSite,
} from "@/lib/api/github";
import { failureText } from "@/lib/api/describe-failure";

export function GithubProjectLogin({
  site,
  onChanged,
  openEditor = false,
  hidden = false,
  restoreFocus = true,
}: {
  site: GithubProjectSite;
  onChanged: () => void;
  openEditor?: boolean;
  hidden?: boolean;
  /** Whether a draft can take focus when the page becomes visible again. */
  restoreFocus?: boolean;
}) {
  const [openedByRecovery, setOpenedByRecovery] = useState(openEditor);
  const [editing, setEditing] = useState(openEditor);
  const [busy, setBusy] = useState(false);
  const [draft, setDraft] = useState(site.login ?? "");
  const [failure, setFailure] = useState("");
  const wasEditing = useRef(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const formId = useId();
  const inputId = useId();
  const helpId = useId();
  const summaryId = useId();
  if (openedByRecovery !== openEditor) {
    setOpenedByRecovery(openEditor);
    if (openEditor) {
      setEditing(true);
      setDraft(site.login ?? "");
      setFailure("");
    }
  }
  useEffect(() => {
    const justOpened = editing && !wasEditing.current;
    wasEditing.current = editing;
    if (editing && !hidden && (justOpened || openEditor || restoreFocus))
      input.current?.focus();
  }, [editing, hidden, openEditor, restoreFocus]);

  async function save(login: string | null) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try {
      await setGithubProjectLogin(site.project.id, site.host, login);
      setEditing(false);
      toggle.current?.focus();
      onChanged();
    } catch (reason) {
      setFailure(failureText(reason, "save the Project login"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <SettingsRow
        title={`GitHub login for ${site.project.name}`}
        descriptionId={summaryId}
        description={
          <>
            {site.host} · <span>{site.login ?? "Active GitHub CLI login"}</span>
          </>
        }
        trailing={
          <Button
            ref={toggle}
            type="button"
            size="sm"
            variant="outline"
            aria-label={`GitHub login for ${site.project.name}`}
            aria-describedby={summaryId}
            aria-expanded={editing}
            aria-controls={editing ? formId : undefined}
            aria-disabled={busy || undefined}
            onClick={() => {
              if (busy) return;
              setDraft(site.login ?? "");
              setFailure("");
              setEditing(!editing);
            }}
          >
            {editing ? "Close" : "Change login"}
          </Button>
        }
      />
      {editing && (
        <form
          id={formId}
          className="github-login-form flex flex-col gap-3 px-4 pb-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (draft.trim()) void save(draft.trim());
          }}
        >
          <FieldGroup>
            <Field data-disabled={busy || undefined}>
              <FieldLabel htmlFor={inputId}>GitHub CLI login</FieldLabel>
              <Input
                id={inputId}
                ref={input}
                value={draft}
                aria-describedby={helpId}
                autoComplete="off"
                spellCheck={false}
                disabled={busy}
                onChange={(event) => setDraft(event.target.value)}
              />
              <FieldDescription id={helpId}>
                Use a login already signed into the GitHub CLI for {site.host}.
              </FieldDescription>
            </Field>
          </FieldGroup>
          {failure && (
            <Alert tone="error" size="compact">
              <AlertDescription>{failure}</AlertDescription>
            </Alert>
          )}
          <div className="flex justify-end gap-2">
            {site.login && (
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={() => void save(null)}
              >
                Use active login
              </Button>
            )}
            <Button type="submit" size="sm" disabled={busy || !draft.trim()}>
              {busy ? "Saving…" : "Save Project login"}
            </Button>
          </div>
        </form>
      )}
    </>
  );
}
