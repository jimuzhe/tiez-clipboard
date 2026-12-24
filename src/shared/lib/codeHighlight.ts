/**
 * Language detection (ours) and syntax highlighting (Prism) for clipboard code
 * snippets and text file previews. Renders token arrays (never raw HTML) and
 * skips oversized/minified input so switching entries stays instant.
 */
import Prism from "./prism";

export type TokenKind =
  | "plain"
  | "keyword"
  | "string"
  | "comment"
  | "number"
  | "function"
  | "tag"
  | "flag";

export interface CodeToken {
  kind: TokenKind;
  text: string;
}

export type CodeLangId =
  | "shell"
  | "json"
  | "sql"
  | "html"
  | "css"
  | "yaml"
  | "toml"
  | "rust"
  | "python"
  | "go"
  | "typescript"
  | "javascript"
  | "java"
  | "c"
  | "markdown"
  | "code";

export interface CodeLanguageInfo {
  id: CodeLangId;
  label: string;
}

export interface HighlightedResult {
  language: CodeLanguageInfo;
  lines: CodeToken[][];
  lineCount: number;
  highlighted: boolean;
}

const MAX_HIGHLIGHT_CHARS = 24_000;
const MAX_HIGHLIGHT_LINES = 400;
const MAX_SINGLE_LINE_CHARS = 1_500;

const LANG_LABELS: Record<CodeLangId, string> = {
  shell: "Shell",
  json: "JSON",
  sql: "SQL",
  html: "HTML",
  css: "CSS",
  yaml: "YAML",
  toml: "TOML",
  rust: "Rust",
  python: "Python",
  go: "Go",
  typescript: "TypeScript",
  javascript: "JavaScript",
  java: "Java",
  c: "C/C++",
  markdown: "Markdown",
  code: "Code",
};

const EXT_TO_LANG: Record<string, CodeLangId> = {
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  json: "json",
  sql: "sql",
  html: "html",
  htm: "html",
  xml: "html",
  svg: "html",
  css: "css",
  scss: "css",
  yaml: "yaml",
  yml: "yaml",
  toml: "toml",
  rs: "rust",
  py: "python",
  go: "go",
  ts: "typescript",
  tsx: "typescript",
  js: "javascript",
  jsx: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  java: "java",
  kt: "java",
  c: "c",
  h: "c",
  cpp: "c",
  hpp: "c",
  cc: "c",
  md: "markdown",
  markdown: "markdown",
};

const SHELL_COMMANDS = new Set([
  "git", "npm", "npx", "pnpm", "yarn", "bun", "node", "deno", "python", "python3",
  "pip", "pip3", "uv", "cargo", "rustc", "rustup", "go", "docker", "kubectl", "helm",
  "brew", "apt", "apt-get", "yum", "dnf", "pacman", "curl", "wget", "ssh", "scp",
  "rsync", "tar", "zip", "unzip", "chmod", "chown", "cp", "mv", "rm", "mkdir", "rmdir",
  "ls", "ll", "cd", "pwd", "cat", "head", "tail", "grep", "rg", "sed", "awk", "find",
  "echo", "export", "source", "sudo", "kill", "pkill", "ps", "lsof", "make", "cmake",
  "gh", "az", "aws", "gcloud", "firebase", "wrangler", "tauri", "vite", "vitest",
]);

const langInfo = (id: CodeLangId): CodeLanguageInfo => ({
  id,
  label: LANG_LABELS[id],
});

export const detectCodeLanguage = (code: string, filePath?: string): CodeLanguageInfo => {
  if (filePath) {
    const ext = filePath.split(".").pop()?.toLowerCase() ?? "";
    if (ext && EXT_TO_LANG[ext]) {
      return langInfo(EXT_TO_LANG[ext]);
    }
  }

  const trimmed = code.trim();
  if (!trimmed) return langInfo("code");

  // 1. JSON
  if (
    (trimmed.startsWith("{") && trimmed.endsWith("}")) ||
    (trimmed.startsWith("[") && trimmed.endsWith("]"))
  ) {
    if (/"[^"]+"\s*:/.test(trimmed)) {
      try {
        JSON.parse(trimmed);
        return langInfo("json");
      } catch {
        // Might be JS object literal; continue checking.
      }
    }
  }

  // 2. HTML / XML / SVG
  if (/^<!DOCTYPE\s+html/i.test(trimmed) || /^<(?:html|head|body|div|span|section|main|article|header|footer|svg|template|table|ul|ol|form|script|style)\b/i.test(trimmed)) {
    return langInfo("html");
  }

  // 3. SQL
  if (/^\s*(?:SELECT|INSERT\s+INTO|UPDATE\s+\S+\s+SET|DELETE\s+FROM|CREATE\s+(?:TABLE|INDEX|VIEW)|ALTER\s+TABLE|WITH\s+\w+\s+AS)\b/im.test(trimmed)) {
    return langInfo("sql");
  }

  // 4. Shell / CLI commands
  if (/^#!\/.*(?:sh|bash|zsh)\b/.test(trimmed)) return langInfo("shell");
  const nonEmptyLines = trimmed.split(/\r?\n/).map((l) => l.trim()).filter((l) => l && !l.startsWith("#"));
  if (nonEmptyLines.length > 0) {
    const shellHits = nonEmptyLines.filter((line) => {
      const stripped = line.replace(/^\$\s+/, "");
      const firstWord = stripped.split(/\s+/)[0]?.toLowerCase() ?? "";
      return SHELL_COMMANDS.has(firstWord);
    }).length;
    if (shellHits > 0 && shellHits / nonEmptyLines.length >= 0.5) {
      return langInfo("shell");
    }
  }

  // 5. Rust
  if (/\b(?:pub\s+fn|fn\s+\w+\s*\(|let\s+mut\b|impl(?:\s*<|\s+\w+)|#\[(?:derive|cfg|test)|println!|format!|::<\w)/.test(trimmed)) {
    return langInfo("rust");
  }

  // 6. Python
  if (/^\s*(?:def\s+\w+\s*\(|from\s+[\w.]+\s+import\s+|class\s+\w+(?:\([^)]*\))?\s*:|elif\s+|if\s+__name__\s*==)/m.test(trimmed)) {
    return langInfo("python");
  }

  // 7. Go
  if (/^\s*(?:package\s+\w+|func\s+(?:\([^)]*\)\s*)?\w+\s*\()/m.test(trimmed) && (trimmed.includes(":=") || /\bfmt\./.test(trimmed) || /\bpackage\s+\w+/.test(trimmed))) {
    return langInfo("go");
  }

  // 8. C / C++
  if (/^\s*#include\s*[<"]/m.test(trimmed) || /\bstd::\w+/.test(trimmed)) {
    return langInfo("c");
  }

  // 9. Java
  if (/\b(?:public\s+class|private\s+static\s+final|System\.out\.print)\b/.test(trimmed)) {
    return langInfo("java");
  }

  // 10. TypeScript vs JavaScript
  if (/\b(?:interface\s+\w+|type\s+\w+\s*=|import\s+type\b|:\s*(?:string|number|boolean|unknown|never|Record<|Array<))/.test(trimmed)) {
    return langInfo("typescript");
  }
  if (/\b(?:const|let|var|function|async|export\s+default|console\.log)\b/.test(trimmed) || /=>\s*[{(]/.test(trimmed)) {
    return langInfo("javascript");
  }

  // 11. CSS
  if (/(?:^|\n)\s*(?:@media|@keyframes|:root|[.#]?[a-zA-Z_-][\w\s>+~:(),-]*)\s*\{\s*[\s\S]*?[a-z-]+\s*:\s*[^;{}]+;/m.test(trimmed)) {
    return langInfo("css");
  }

  // 12. TOML / YAML
  if (/^\s*\[[\w.-]+\]\s*$/m.test(trimmed) && /^\s*[\w.-]+\s*=\s*.+$/m.test(trimmed)) {
    return langInfo("toml");
  }
  if (/^\s*[a-zA-Z_][\w-]*:\s*(?:\S.*)?$/m.test(trimmed) && /^\s*-\s+\S+/m.test(trimmed)) {
    return langInfo("yaml");
  }

  return langInfo("code");
};

const pushToken = (tokens: CodeToken[], kind: TokenKind, text: string) => {
  if (!text) return;
  const last = tokens[tokens.length - 1];
  if (last && last.kind === kind) {
    last.text += text;
  } else {
    tokens.push({ kind, text });
  }
};

const PRISM_GRAMMAR: Record<CodeLangId, string | null> = {
  shell: "bash",
  json: "json",
  sql: "sql",
  html: "markup",
  css: "css",
  yaml: "yaml",
  toml: "toml",
  rust: "rust",
  python: "python",
  go: "go",
  typescript: "typescript",
  javascript: "javascript",
  java: "java",
  c: "cpp",
  markdown: null,
  code: "clike",
};

// Prism's token names (or aliases) folded into the few colours TieZ themes define.
const KIND_BY_PRISM: Record<string, TokenKind> = {
  comment: "comment", prolog: "comment", doctype: "comment", cdata: "comment", shebang: "comment",
  string: "string", char: "string", "attr-value": "string", "template-string": "string", regex: "string", url: "string",
  number: "number", constant: "number",
  keyword: "keyword", boolean: "keyword", null: "keyword", builtin: "keyword", important: "keyword", atrule: "keyword",
  function: "function", "function-name": "function", "class-name": "function", property: "function", "attr-name": "function", key: "function",
  tag: "tag", variable: "tag", symbol: "tag", macro: "tag", entity: "tag", namespace: "tag", environment: "tag", "assign-left": "tag",
  parameter: "flag",
  punctuation: "plain", operator: "plain",
};
// In a shell line the command is what stands out, so Prism's `function`
// (git, npm, docker, …) reads as a keyword there.
const SHELL_KIND: Record<string, TokenKind> = { function: "keyword" };

type PrismStream = string | Prism.Token | Array<string | Prism.Token>;

const tokenKind = (token: Prism.Token, inherited: TokenKind, shell: boolean): TokenKind => {
  const aliases = Array.isArray(token.alias) ? token.alias : token.alias ? [token.alias] : [];
  for (const name of [token.type, ...aliases]) {
    const kind = (shell && SHELL_KIND[name]) || KIND_BY_PRISM[name];
    if (kind) return kind;
  }
  return inherited;
};

const flatten = (stream: PrismStream, kind: TokenKind, shell: boolean, out: CodeToken[]) => {
  if (typeof stream === "string") {
    out.push({ kind, text: stream });
  } else if (Array.isArray(stream)) {
    for (const part of stream) flatten(part, kind, shell, out);
  } else {
    flatten(stream.content as PrismStream, tokenKind(stream, kind, shell), shell, out);
  }
};

// Tokenizes the whole snippet at once (block comments and strings can span
// lines), then cuts the tokens back into the original lines.
const tokenizeLines = (code: string, grammarId: string, shell: boolean): CodeToken[][] => {
  const grammar = Prism.languages[grammarId];
  const pieces: CodeToken[] = [];
  flatten(Prism.tokenize(code, grammar), "plain", shell, pieces);

  const lines: CodeToken[][] = [[]];
  for (const piece of pieces) {
    const parts = piece.text.split("\n");
    parts.forEach((part, idx) => {
      if (idx > 0) lines.push([]);
      pushToken(lines[lines.length - 1], piece.kind, part);
    });
  }
  return lines;
};

export const highlightCode = (code: string, filePath?: string): HighlightedResult => {
  const language = detectCodeLanguage(code, filePath);
  const rawLines = code.split(/\r?\n/);
  const lineCount = rawLines.length;

  const tooLarge =
    code.length > MAX_HIGHLIGHT_CHARS ||
    lineCount > MAX_HIGHLIGHT_LINES ||
    rawLines.some((line) => line.length > MAX_SINGLE_LINE_CHARS);

  if (tooLarge || !PRISM_GRAMMAR[language.id]) {
    return {
      language,
      lines: rawLines.map((line) => [{ kind: "plain", text: line }]),
      lineCount,
      highlighted: false,
    };
  }

  const grammarId = PRISM_GRAMMAR[language.id];
  const lines = grammarId && Prism.languages[grammarId]
    ? tokenizeLines(code.replace(/\r\n/g, "\n"), grammarId, language.id === "shell")
    : rawLines.map((line) => (line ? [{ kind: "plain" as const, text: line }] : []));

  return {
    language,
    lines,
    lineCount,
    highlighted: true,
  };
};
