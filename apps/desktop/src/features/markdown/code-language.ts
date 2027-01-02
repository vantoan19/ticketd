const languageLabels = new Map([
  ["typescript", "TypeScript"],
  ["ts", "TypeScript"],
  ["javascript", "JavaScript"],
  ["js", "JavaScript"],
  ["json", "JSON"],
  ["rust", "Rust"],
  ["python", "Python"],
  ["py", "Python"],
  ["bash", "Bash"],
  ["sh", "Bash"],
  ["shell", "Bash"],
  ["sql", "SQL"],
  ["html", "HTML"],
  ["xml", "XML"],
  ["css", "CSS"],
  ["markdown", "Markdown"],
  ["md", "Markdown"],
]);

/** Display names do not replace the fence's stored language token. */
export function codeLanguageLabel(language: string): string {
  return languageLabels.get(language.toLowerCase()) ?? language;
}

const languages = new Map([
  ["ts", "typescript"],
  ["tsx", "typescript"],
  ["js", "javascript"],
  ["jsx", "javascript"],
  ["mjs", "javascript"],
  ["cjs", "javascript"],
  ["rs", "rust"],
  ["py", "python"],
  ["md", "markdown"],
  ["sh", "bash"],
  ["html", "xml"],
  ["svg", "xml"],
]);

export function languageOf(path: string) {
  const extension =
    path.split(/[/\\]/).at(-1)?.split(".").at(-1)?.toLowerCase() ?? "";
  return languages.get(extension) ?? extension;
}
