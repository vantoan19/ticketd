import { useId, useRef, useState } from "react";
import { Ban, Tag, Upload } from "lucide-react";
import { RadioGroup } from "radix-ui";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { failureText } from "@/lib/api/describe-failure";
import {
  ticketTagColors,
  ticketTagGlyphs,
  ticketTagGroupsClient,
  type TicketTag,
  type TicketTagColor,
  type TicketTagGlyph,
  type TicketTagIcon,
} from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import {
  readTagIcon,
  tagIconFileTypes,
} from "@/features/settings/tags/tag-icon-import";
import {
  ticketTagVocabularyRead,
  updateRead,
  useWrote,
} from "@/lib/workspace-reads";

const glyphNames = {
  bug: "Bug",
  pen_tool: "Pen tool",
  sparkles: "Sparkles",
  flask_conical: "Flask",
  wrench: "Wrench",
} satisfies Record<TicketTagGlyph, string>;

const iconButtonClass =
  "grid size-7 place-items-center rounded-md border border-transparent text-muted-foreground data-[state=checked]:border-input data-[state=checked]:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60";

function tagColorName(color: TicketTagColor) {
  return color.charAt(0).toUpperCase() + color.slice(1);
}

export function TagAppearancePage({
  tag,
  group,
  blocked,
  onBack,
}: {
  tag: TicketTag;
  group: string;
  blocked: string | null;
  onBack: () => void;
}) {
  const fileInput = useRef<HTMLInputElement>(null);
  const [iconSaving, setIconSaving] = useState(false);
  const [iconError, setIconError] = useState("");
  const [colorSaving, setColorSaving] = useState(false);
  const [descriptionSaving, setDescriptionSaving] = useState(false);
  const descriptionSave = useRef<Promise<boolean> | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [colorError, setColorError] = useState("");
  const [descriptionError, setDescriptionError] = useState("");
  const descriptionId = useId();
  const wrote = useWrote();
  const text = draft ?? tag.description ?? "";
  const canDiscard =
    !descriptionSaving &&
    !!(descriptionError || blocked) &&
    draft !== null &&
    draft.trim() !== (tag.description ?? "");
  const iconValue =
    tag.icon?.kind === "builtin" ? tag.icon.glyph : (tag.icon?.kind ?? "none");
  async function saveIcon(icon: TicketTagIcon | null, file?: File) {
    if (blocked || iconSaving) return;
    setIconSaving(true);
    setIconError("");
    try {
      let selected = icon;
      if (file) {
        try {
          selected = { kind: "image", png: await readTagIcon(file) };
        } catch (reason) {
          setIconError(
            reason instanceof Error
              ? reason.message
              : "Couldn’t read this image.",
          );
          return;
        }
      }
      await ticketTagGroupsClient.updateIcon(tag.id, selected);
      await wrote({
        fills: [
          updateRead(ticketTagVocabularyRead, null, (vocabulary) => ({
            ...vocabulary,
            tags: vocabulary.tags.map((current) =>
              current.id === tag.id ? { ...current, icon: selected } : current,
            ),
          })),
        ],
      });
    } catch (reason) {
      setIconError(
        failureText(
          reason,
          file ? "import the tag image" : "save the tag icon",
        ),
      );
    } finally {
      setIconSaving(false);
    }
  }
  async function setColor(color: TicketTagColor) {
    if (blocked || colorSaving || color === tag.color) return;
    setColorSaving(true);
    setColorError("");
    try {
      await ticketTagGroupsClient.updateColor(tag.id, color);
      await wrote();
    } catch (reason) {
      setColorError(failureText(reason, "save the tag color"));
    } finally {
      setColorSaving(false);
    }
  }
  function saveDescription(): boolean | Promise<boolean> {
    if (descriptionSave.current) return descriptionSave.current;
    if (draft === null) return true;
    const trimmed = draft.trim();
    if (trimmed === (tag.description ?? "")) {
      setDraft(null);
      return true;
    }
    if (blocked) return false;
    setDescriptionSaving(true);
    setDescriptionError("");
    descriptionSave.current = ticketTagGroupsClient
      .updateDescription(tag.id, trimmed || null)
      .then(async () => {
        await wrote();
        setDraft(null);
        return true;
      })
      .catch((reason: unknown) => {
        setDescriptionError(failureText(reason, "save the tag description"));
        return false;
      })
      .finally(() => {
        descriptionSave.current = null;
        setDescriptionSaving(false);
      });
    return descriptionSave.current;
  }
  function back() {
    // A pointer click may have started this save on blur. Escape can get here first.
    const saved = saveDescription();
    if (saved === true) onBack();
    else if (saved !== false) {
      void saved.then((success) => {
        if (success) onBack();
      });
    }
  }
  return (
    <SettingsDrillIn
      parent="tags"
      label={tag.name}
      icon={Tag}
      iconContent={
        <TagChoiceIcon color={tag.color} icon={tag.icon} size="tile" />
      }
      lede={`${group} · ${plural(tag.usage_count, "ticket")}`}
      onBack={back}
    >
      {blocked && (
        <p role="status" className="text-sm text-muted-foreground">
          {blocked}
        </p>
      )}
      <SettingsSection title="Appearance">
        <SettingsList>
          <SettingsRow
            title="Icon"
            description={iconError && <span role="alert">{iconError}</span>}
            trailing={
              <>
                <input
                  ref={fileInput}
                  type="file"
                  accept={tagIconFileTypes}
                  aria-label="Choose a tag image"
                  hidden
                  onChange={(event) => {
                    const file = event.currentTarget.files?.[0];
                    // Picking the same file again should still dispatch change.
                    event.currentTarget.value = "";
                    if (file) void saveIcon(null, file);
                  }}
                />
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={!!blocked || iconSaving}
                  onClick={() => fileInput.current?.click()}
                >
                  <Upload aria-hidden data-icon="inline-start" />
                  {tag.icon?.kind === "image"
                    ? "Replace image…"
                    : "Upload image…"}
                </Button>
              </>
            }
          >
            <RadioGroup.Root
              aria-label="Icon"
              aria-busy={iconSaving || undefined}
              aria-disabled={iconSaving || undefined}
              value={iconValue}
              disabled={!!blocked}
              onValueChange={(value) => {
                const glyph = ticketTagGlyphs.find(
                  (option) => option === value,
                );
                if (glyph) void saveIcon({ kind: "builtin", glyph });
                else if (value === "none") void saveIcon(null);
              }}
              className="flex flex-wrap gap-1 aria-disabled:opacity-60"
            >
              <RadioGroup.Item
                value="none"
                aria-label="No icon"
                title="No icon"
                className={iconButtonClass}
              >
                <Ban size={16} aria-hidden />
              </RadioGroup.Item>
              {ticketTagGlyphs.map((glyph) => (
                <RadioGroup.Item
                  key={glyph}
                  value={glyph}
                  aria-label={glyphNames[glyph]}
                  title={glyphNames[glyph]}
                  className={iconButtonClass}
                >
                  <TagChoiceIcon
                    color={iconValue === glyph ? tag.color : "neutral"}
                    icon={{ kind: "builtin", glyph }}
                  />
                </RadioGroup.Item>
              ))}
              {tag.icon?.kind === "image" && (
                <RadioGroup.Item
                  value="image"
                  aria-label="Uploaded image"
                  title="Uploaded image"
                  className={iconButtonClass}
                >
                  <TagChoiceIcon icon={tag.icon} />
                </RadioGroup.Item>
              )}
            </RadioGroup.Root>
          </SettingsRow>
          <SettingsRow
            title="Color"
            description={
              colorError ? (
                <span role="alert">{colorError}</span>
              ) : (
                tagColorName(tag.color)
              )
            }
            trailing={
              <RadioGroup.Root
                aria-label="Color"
                aria-busy={colorSaving || undefined}
                aria-disabled={colorSaving || undefined}
                value={tag.color}
                disabled={!!blocked}
                onValueChange={(value) => {
                  const color = ticketTagColors.find(
                    (option) => option === value,
                  );
                  if (color) void setColor(color);
                }}
                className="flex flex-wrap gap-0.5 aria-disabled:opacity-60"
              >
                {ticketTagColors.map((color) => (
                  <RadioGroup.Item
                    key={color}
                    value={color}
                    aria-label={tagColorName(color)}
                    title={tagColorName(color)}
                    className="grid size-8 place-items-center rounded-full border-2 border-transparent data-[state=checked]:border-current focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60"
                  >
                    <TagChoiceIcon color={color} size="swatch" />
                  </RadioGroup.Item>
                ))}
              </RadioGroup.Root>
            }
          />
          <SettingsRow
            variant="stacked"
            title={<label htmlFor={descriptionId}>Description</label>}
          >
            <Input
              id={descriptionId}
              value={text}
              disabled={!!blocked}
              readOnly={descriptionSaving}
              aria-invalid={descriptionError ? true : undefined}
              onChange={(event) => {
                setDescriptionError("");
                setDraft(event.currentTarget.value);
              }}
              onBlur={() => {
                // A failed draft waits for Enter or Back, including when focus
                // moves to the discard button.
                if (!descriptionError) void saveDescription();
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  void saveDescription();
                }
              }}
            />
            {descriptionError && (
              <p role="alert" className="text-sm">
                {descriptionError}
              </p>
            )}
            {canDiscard && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="self-start"
                onClick={() => {
                  if (descriptionSave.current) return;
                  setDraft(null);
                  onBack();
                }}
              >
                Discard changes
              </Button>
            )}
          </SettingsRow>
        </SettingsList>
      </SettingsSection>
    </SettingsDrillIn>
  );
}
