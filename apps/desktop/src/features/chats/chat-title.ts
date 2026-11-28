type ValidatedChatTitle = { title: string; error: null } | { error: string };

/** Mirrors set_chat_title for dialog feedback and the browser preview. */
export function validateChatTitle(draft: string): ValidatedChatTitle {
  // Rust's str::trim uses Unicode White_Space, which differs from JS trim().
  const title = draft.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
  if (!title) return { error: "Enter a Chat title." };
  if (/[\n\r\u2028\u2029]/u.test(title))
    return { error: "Use a single line for the Chat title." };
  if ([...title].length > 1000)
    return { error: "Use 1000 characters or fewer." };
  return { title, error: null };
}
