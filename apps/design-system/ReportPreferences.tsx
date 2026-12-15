import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { FileText } from "lucide-react";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import {
  SettingsStateContext,
  useSettingsState,
} from "@/features/settings/use-settings-state";
import {
  Sheet,
  SheetHeader,
  SheetContent,
  SheetTitle,
  SheetDescription,
} from "@/components/ui/sheet";
import {
  Alert,
  AlertTitle,
  AlertDescription,
  AlertActions,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Field, FieldError } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";

function AuthorRow({ conflict }: { conflict: boolean }) {
  const [saved, setSaved] = useState("Sam Lee");
  const [draft, setDraft] = useState("");
  const [phase, setPhase] = useState<
    "idle" | "editing" | "saving" | "conflict"
  >("idle");
  const editing = phase !== "idle";
  const pending = phase === "saving";
  const concurrent = phase === "conflict";
  const invalid = !draft.trim();
  const authorId = useId();
  const errorId = useId();
  const edit = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const restore = useRef(false);
  const changedElsewhere = useRef(false);

  useLayoutEffect(() => {
    if (!editing && restore.current) {
      if (document.activeElement === document.body) edit.current?.focus();
      restore.current = false;
    }
  }, [editing]);

  useEffect(() => {
    if (!pending) return;
    const timer = setTimeout(() => {
      if (conflict && !changedElsewhere.current) {
        changedElsewhere.current = true;
        setSaved("Alex Chen");
        setPhase("conflict");
        return;
      }
      setSaved(draft.trim());
      setPhase("idle");
    }, 450);
    return () => clearTimeout(timer);
  }, [conflict, draft, pending]);

  return (
    <SettingsRow
      title="Author"
      titleId={authorId}
      variant={editing ? "stacked" : "center"}
      description={editing ? "Press Enter to save or Escape to cancel." : saved}
      trailing={
        !editing && (
          <Button
            size="sm"
            variant="outline"
            ref={edit}
            aria-label="Edit author"
            onClick={() => {
              setDraft(saved);
              setPhase("editing");
              restore.current = true;
            }}
          >
            Edit
          </Button>
        )
      }
    >
      {editing && (
        <form
          className="grid gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (invalid) {
              input.current?.focus();
              return;
            }
            if (phase === "editing") setPhase("saving");
          }}
          onKeyDown={(event) => {
            if (
              event.key === "Escape" &&
              !event.nativeEvent.isComposing &&
              !pending
            ) {
              event.preventDefault();
              setPhase("idle");
            }
          }}
        >
          <Field>
            <Input
              ref={input}
              autoFocus
              variant="inline"
              aria-labelledby={authorId}
              aria-invalid={invalid}
              aria-describedby={invalid ? errorId : undefined}
              value={draft}
              readOnly={pending}
              onChange={(event) => setDraft(event.target.value)}
            />
            {invalid && (
              <FieldError id={errorId}>Enter an author name.</FieldError>
            )}
          </Field>
          {concurrent ? (
            <Alert tone="attention">
              <AlertTitle>Author changed elsewhere</AlertTitle>
              <AlertDescription>
                The current author is {saved}. Keep that name or replace it with
                your edit.
              </AlertDescription>
              <AlertActions
                trailing={
                  <>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => setPhase("idle")}
                    >
                      Use current version
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      disabled={invalid}
                      onClick={() => {
                        setSaved(draft.trim());
                        setPhase("idle");
                      }}
                    >
                      Save my version
                    </Button>
                  </>
                }
              />
            </Alert>
          ) : (
            <div className="flex flex-wrap items-center justify-end gap-2">
              <span role="status" className="text-xs text-muted-foreground">
                {pending ? "Saving…" : ""}
              </span>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={pending}
                onClick={() => setPhase("idle")}
              >
                Cancel
              </Button>
              <Button size="sm" type="submit" busy={pending} disabled={invalid}>
                Save
              </Button>
            </div>
          )}
        </form>
      )}
    </SettingsRow>
  );
}

export function ReportPreferences({ conflict }: { conflict: boolean }) {
  const settings = useSettingsState();
  const [navOpen, setNavOpen] = useState(false);
  const [dates, setDates] = useState(false);
  const author = useRef<HTMLHeadingElement>(null);
  const content = useRef<HTMLHeadingElement>(null);
  const target = useRef<HTMLHeadingElement | null>(null);
  const datesId = useId();
  return (
    <div className="flex h-96 min-w-0 flex-col">
      <SettingsStateContext value={{ ...settings, navOpen, setNavOpen }}>
        <div className="settings-page">
          <SettingsPage
            group="Workspace"
            label="Report defaults"
            icon={FileText}
            focusTitle={false}
            lede={
              conflict
                ? "Edit the author. The first save reveals a newer value from a teammate."
                : "Choose the author and content for new reports."
            }
          >
            <SettingsSection title="Byline" headingRef={author} focusTarget>
              <SettingsList>
                <AuthorRow conflict={conflict} />
              </SettingsList>
            </SettingsSection>
            <SettingsSection title="Content" headingRef={content} focusTarget>
              <SettingsList>
                <SettingsRow
                  title="Include dates"
                  titleId={datesId}
                  description="Add the reporting period to each heading."
                  trailing={
                    <Switch
                      aria-labelledby={datesId}
                      checked={dates}
                      onCheckedChange={setDates}
                    />
                  }
                />
              </SettingsList>
            </SettingsSection>
          </SettingsPage>
        </div>
        <Sheet open={navOpen} onOpenChange={setNavOpen}>
          <SheetContent
            side="left"
            size="nav"
            onCloseAutoFocus={(event) => {
              if (target.current) {
                event.preventDefault();
                target.current.focus();
                target.current = null;
              }
            }}
          >
            <SheetHeader>
              <SheetTitle>Report defaults</SheetTitle>
              <SheetDescription>Jump to a section.</SheetDescription>
            </SheetHeader>
            <div className="grid gap-1 px-4">
              {[
                { label: "Byline", ref: author },
                { label: "Content", ref: content },
              ].map(({ label, ref }) => (
                <Button
                  variant="ghost"
                  key={label}
                  onClick={() => {
                    target.current = ref.current;
                    setNavOpen(false);
                  }}
                >
                  {label}
                </Button>
              ))}
            </div>
          </SheetContent>
        </Sheet>
      </SettingsStateContext>
    </div>
  );
}
