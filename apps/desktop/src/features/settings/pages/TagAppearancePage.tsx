import { useId, useState } from "react";
import { Tag } from "lucide-react";
import { RadioGroup } from "radix-ui";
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
  ticketTagGroupsClient,
  type TicketTag,
  type TicketTagColor,
} from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads";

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
  const [colorSaving, setColorSaving] = useState(false);
  const [descriptionSaving, setDescriptionSaving] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const [colorError, setColorError] = useState("");
  const [descriptionError, setDescriptionError] = useState("");
  const descriptionId = useId();
  const wrote = useWrote();
  const text = draft ?? tag.description ?? "";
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
  async function saveDescription() {
    if (blocked || descriptionSaving || draft === null) return;
    const trimmed = draft.trim();
    if (trimmed === (tag.description ?? "")) {
      setDraft(null);
      return;
    }
    setDescriptionSaving(true);
    setDescriptionError("");
    try {
      await ticketTagGroupsClient.updateDescription(tag.id, trimmed || null);
      await wrote();
      setDraft(null);
    } catch (reason) {
      setDescriptionError(failureText(reason, "save the tag description"));
    } finally {
      setDescriptionSaving(false);
    }
  }
  return (
    <SettingsDrillIn
      parent="tags"
      label={tag.name}
      icon={Tag}
      iconContent={<TagChoiceIcon color={tag.color} size="tile" />}
      lede={`${group} · ${plural(tag.usage_count, "ticket")}`}
      onBack={onBack}
    >
      {blocked && (
        <p role="status" className="text-sm text-muted-foreground">
          {blocked}
        </p>
      )}
      <SettingsSection title="Appearance">
        <SettingsList>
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
                value={tag.color}
                disabled={!!blocked}
                onValueChange={(value) => {
                  const color = ticketTagColors.find(
                    (option) => option === value,
                  );
                  if (color) void setColor(color);
                }}
                className="flex flex-wrap gap-0.5"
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
              onBlur={() => void saveDescription()}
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
          </SettingsRow>
        </SettingsList>
      </SettingsSection>
    </SettingsDrillIn>
  );
}
