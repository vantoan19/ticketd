import type { DesktopIconName } from "@/components/ui/desktop-icon";

/** Stored names of the 96 built-in tag glyphs (mirrors `tag-glyphs.ts`). */
const KNOWN_TAG_GLYPHS: ReadonlySet<string> = new Set(
  "bug sparkles square_check pen_tool clipboard_check flask_conical wrench broom lightbulb book_open circle_question_mark trending_up flag flame zap star chevrons_up equal chevrons_down triangle_alert eye circle_check circle_x circle_pause code terminal git_branch git_pull_request database cloud package rocket shield key_round plug gauge palette paintbrush layout_dashboard shapes image type file_text video megaphone newspaper languages accessibility monitor laptop smartphone tablet watch globe app_window keyboard mouse_pointer_click wifi hard_drive puzzle user users user_plus bot message_circle messages_square mail bell thumbs_up heart handshake life_buoy calendar calendar_check clock hourglass timer alarm_clock repeat target milestone map list_todo square_kanban bookmark pin link paperclip folder archive lock credit_card building_complex chart_column trophy gift".split(
    " ",
  ),
);

/** Resolves a stored built-in tag glyph name to its `DesktopIconName`, or undefined if unknown. */
export function tagGlyphIcon(name: string): DesktopIconName | undefined {
  if (!KNOWN_TAG_GLYPHS.has(name)) return undefined;
  return name.replace(/(?:^|_)([a-z])/g, (_, letter: string) =>
    letter.toUpperCase(),
  ) as DesktopIconName;
}
