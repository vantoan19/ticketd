import type { DesktopIconName } from "@/components/ui/desktop-icon";
import type { ArtifactType, ArtifactView } from "@/lib/api/artifacts";

export const typeNames: Record<ArtifactType, string> = {
  design: "Design",
  image: "Image",
  video: "Video",
  audio: "Audio",
  presentation: "Presentation",
  spreadsheet: "Spreadsheet",
  file: "File",
};

export const typeIcons: Record<ArtifactType, DesktopIconName> = {
  design: "PenTool",
  image: "Image",
  video: "FilePlay",
  audio: "AudioLines",
  presentation: "Presentation",
  spreadsheet: "Table",
  file: "File",
};

const extension = (filename: string) =>
  /\.([a-z0-9]{1,5})$/i.exec(filename)?.[1]?.toUpperCase();

/** A plain file is named by its format ("PDF", "HTML"); the other types by their type. */
export function kindLabel(type: ArtifactType, filename: string | undefined) {
  return type === "file"
    ? ((filename && extension(filename)) ?? typeNames.file)
    : typeNames[type];
}

const fileIcons: [RegExp, DesktopIconName][] = [
  [/\.(png|jpe?g|gif|webp|bmp|svg|avif)$/i, "Image"],
  [/\.(html?|js|jsx|ts|tsx|css|json|rs|py|go)$/i, "FileCodeCorner"],
  [/\.(mp4|mov|webm)$/i, "FilePlay"],
  [/\.(mp3|wav|m4a)$/i, "FileHeadphone"],
  [/\.(xlsx?|csv|numbers)$/i, "FileSpreadsheet"],
  [/\.(md|txt|log|pdf|docx?)$/i, "FileText"],
];

export function fileIcon(filename: string): DesktopIconName {
  return fileIcons.find(([pattern]) => pattern.test(filename))?.[1] ?? "File";
}

/** The label at the end of a File's row: what it does in the version. */
export function roleLabel(role: string, primary: boolean) {
  if (primary) return "Primary";
  return role.charAt(0).toUpperCase() + role.slice(1);
}

/**
 * Whether showing this version is following current. While saves compete, nothing is
 * current: `current_version_id` is what they share, and opens as that exact version.
 */
export const followsCurrent = (view: ArtifactView, versionId: string) =>
  !view.unresolved && versionId === view.current_version_id;
