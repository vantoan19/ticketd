import type {
  ChatState,
  HarnessOptions,
  HarnessSetting,
  SettingOption,
} from "@/features/chats/client";
import type { HandoverTo } from "@/features/chats/handover/commands";
import type { HandoverParty } from "@/features/chats/handover/party";

const setting = (
  options: readonly SettingOption[],
  current: string | undefined,
  reason: string | undefined,
): HarnessSetting => ({
  current,
  options: [...options],
  changeable: !reason,
  ...(reason && { reason }),
  applies_from: "next_turn",
});

/** An option for what the host named and the Harness's list does not. */
const named = (id: string, label: string): SettingOption => ({
  id,
  label,
  is_default: false,
  allowed: true,
});

const listing = (
  options: readonly SettingOption[],
  id: string | undefined,
  label = id,
) =>
  !id || options.some((option) => option.id === id)
    ? options
    : [...options, named(id, label ?? id)];

/**
 * The Chat as its model and permission controls would show it with the next one at
 * work. `reason` says why nothing can be changed any more.
 */
export function destinationChat(
  chat: ChatState,
  to: HandoverParty,
  choice: HandoverTo,
  options: HarnessOptions | undefined,
  reason?: string | undefined,
  permissionReason?: string,
): ChatState {
  const models = options?.models ?? [];
  // A handoff may name the model by what it is called rather than by its id.
  const wanted = choice.model ?? to.model;
  const model =
    models.find((one) => one.id === wanted || one.label === wanted)?.id ??
    wanted ??
    models.find((one) => one.is_default)?.id ??
    models[0]?.id;
  const efforts = models.find((one) => one.id === model)?.efforts ?? [];
  const effort =
    choice.effort ?? to.effort ?? efforts.find((one) => one.is_default)?.id;
  const permission =
    choice.permission ?? (reason ? to.permission?.id : undefined);
  return {
    ...chat,
    harness: { ...to.harness },
    settings: {
      model: setting(listing(models, model), model, reason),
      effort: setting(listing(efforts, effort), effort, reason),
      permission: setting(
        listing(
          options?.permission?.options ?? [],
          permission,
          to.permission?.label,
        ),
        permission,
        permissionReason ?? reason,
      ),
    },
  };
}
