import { useEffect, useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { rememberedHarness } from "@/features/chats/harness-selection";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { useTodayRecipients } from "@/features/today/use-today-recipients";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { planningClient, type PlanningSettings } from "@/lib/api/today";

export function TodayPage() {
  const meta = sectionMeta("today");
  const wrote = useWrote();
  const choices = useTodayRecipients(true);
  const [settings, setSettings] = useState<PlanningSettings>();
  const [failure, setFailure] = useState<FailureDescription>();
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let current = true;
    void planningClient.settings().then(
      (value) => {
        if (current) setSettings(value);
      },
      (reason: unknown) => {
        if (current) setFailure(describeFailure(reason, "read Today settings"));
      },
    );
    return () => {
      current = false;
    };
  }, []);

  async function save(patch: Partial<PlanningSettings>) {
    if (!settings || saving) return;
    setSaving(true);
    setFailure(undefined);
    try {
      setSettings(await planningClient.settings({ ...settings, ...patch }));
      await wrote();
    } catch (reason) {
      setFailure(describeFailure(reason, "save Today settings"));
    } finally {
      setSaving(false);
    }
  }

  const helper = settings?.helper;
  const keyOf = ({ kind, id }: { kind: string; id: string }) =>
    [kind, id].join(":");
  const chosen = choices?.find(
    ({ to }) => helper && keyOf(to) === keyOf(helper),
  );
  const fallback = settings?.fallback_app ?? rememberedHarness();
  const selected =
    chosen ??
    choices?.find(({ to }) => to.kind === "app" && to.id === fallback) ??
    choices?.find(({ to }) => to.kind === "app");
  const antigravity = selected?.harness === "antigravity";
  const minute = settings?.weekday_minute ?? 480;
  const times = Array.from({ length: 15 }, (_, item) => 300 + item * 30);
  const clock = new Intl.DateTimeFormat(undefined, {
    hour: "numeric",
    minute: "2-digit",
    timeZone: "UTC",
  });

  return (
    <SettingsPage {...meta}>
      {failure && <FailureAlert failure={failure} />}
      <SettingsSection title="Opening ticketd">
        <SettingsList>
          <SettingsRow
            title="Open ticketd on"
            description="The page you see first."
            trailing={
              <Select
                value={settings?.start_on_today === false ? "tickets" : "today"}
                disabled={!settings || saving}
                onValueChange={(value) =>
                  void save({ start_on_today: value === "today" })
                }
              >
                <SelectTrigger aria-label="Open ticketd on" size="sm">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="today">Today</SelectItem>
                  <SelectItem value="tickets">All tickets</SelectItem>
                </SelectContent>
              </Select>
            }
          />
        </SettingsList>
      </SettingsSection>
      <SettingsSection
        title="Planning with an agent"
        caption="It only suggests. Nothing starts before you say yes. These choices are for this computer."
      >
        <SettingsList>
          <SettingsRow
            title="Who helps you plan"
            description="Any Agent you made, or a Chat app on its own."
            trailing={
              <Select
                value={selected ? keyOf(selected.to) : ""}
                disabled={!settings || !choices?.length || saving}
                onValueChange={(value) => {
                  const next = choices?.find(({ to }) => keyOf(to) === value);
                  if (next)
                    void save({
                      helper: next.to,
                      fallback_app: next.harness,
                      ...(next.harness === "antigravity" && { weekday: false }),
                    });
                }}
              >
                <SelectTrigger aria-label="Who helps you plan" size="sm">
                  <SelectValue placeholder="Choose a helper" />
                </SelectTrigger>
                <SelectContent>
                  {choices?.map((choice) => (
                    <SelectItem key={keyOf(choice.to)} value={keyOf(choice.to)}>
                      {choice.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            }
          />
          <SettingsRow
            title="Suggest to-dos every weekday"
            description={
              antigravity
                ? "Antigravity only helps when you ask."
                : "At this time, or when you open ticketd after it. Uses some of your plan’s limit each day."
            }
            trailing={
              <div className="flex flex-wrap items-center justify-end gap-2">
                <Select
                  value={String(minute)}
                  disabled={!settings || !selected || antigravity || saving}
                  onValueChange={(value) =>
                    void save({ weekday_minute: Number(value) })
                  }
                >
                  <SelectTrigger aria-label="Weekday suggestion time" size="sm">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {times.map((at) => (
                      <SelectItem key={at} value={String(at)}>
                        {clock.format(at * 60_000)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <Switch
                  aria-label="Suggest to-dos every weekday"
                  checked={settings?.weekday ?? false}
                  disabled={!settings || !selected || antigravity || saving}
                  onCheckedChange={(weekday) => {
                    if (selected)
                      void save({
                        weekday,
                        helper: selected.to,
                        fallback_app: selected.harness,
                      });
                  }}
                />
              </div>
            }
          />
          <SettingsRow
            title="Offer suggestions on Today"
            description="Shows the line with Get suggestions. You can write to your agent either way."
            trailing={
              <Switch
                aria-label="Offer suggestions on Today"
                checked={!(settings?.hidden ?? false)}
                disabled={!settings || saving}
                onCheckedChange={(visible) => void save({ hidden: !visible })}
              />
            }
          />
        </SettingsList>
      </SettingsSection>
    </SettingsPage>
  );
}
