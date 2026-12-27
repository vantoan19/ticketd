/** Which drawn face stands for a saved Agent. `AgentFace` draws them. */
export const FACE_KEYS = ["owl", "whale", "fox", "ghost", "cat"] as const;
export type FaceKey = (typeof FACE_KEYS)[number];

/** What a person picks from: the face and what the choice is called. */
export const FACE_CHOICES: readonly { key: FaceKey; label: string }[] = [
  { key: "owl", label: "Scout" },
  { key: "whale", label: "Finn" },
  { key: "fox", label: "Sketch" },
  { key: "ghost", label: "Pip" },
  { key: "cat", label: "Mochi" },
];

/** The saved face, or one that stays the same for this Agent when none was picked. */
export function faceOf(agent: { id: string; avatar: string }): FaceKey | null {
  const saved = FACE_KEYS.find((key) => key === agent.avatar);
  if (saved) return saved;
  if (agent.avatar) return null;
  let sum = 0;
  for (const letter of agent.id) sum = (sum * 31 + letter.charCodeAt(0)) >>> 0;
  return FACE_KEYS[sum % FACE_KEYS.length] ?? "owl";
}
