/**
 * Zero-dependency lightweight syntax highlighter & language detector for
 * clipboard code snippets and text file previews. Renders token arrays (never
 * raw HTML) and skips oversized/minified input so switching entries stays instant.
 */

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

const SQL_KEYWORDS = new Set([
  "select", "from", "where", "insert", "into", "values", "update", "set", "delete",
  "create", "alter", "drop", "table", "index", "view", "join", "left", "right",
  "inner", "outer", "full", "on", "group", "by", "order", "asc", "desc", "limit",
  "offset", "having", "as", "and", "or", "not", "in", "is", "null", "distinct",
  "union", "all", "case", "when", "then", "else", "end", "exists", "like", "between",
  "primary", "key", "foreign", "references", "default", "unique", "constraint",
  "begin", "commit", "rollback", "with", "returning", "conflict", "replace",
]);

const GENERAL_KEYWORDS = new Set([
  // JS / TS
  "import", "export", "from", "default", "const", "let", "var", "function", "return",
  "if", "else", "for", "while", "do", "switch", "case", "break", "continue", "try",
  "catch", "finally", "throw", "new", "class", "extends", "implements", "interface",
  "type", "enum", "async", "await", "yield", "typeof", "instanceof", "in", "of",
  "void", "null", "undefined", "true", "false", "this", "super", "as", "readonly",
  "private", "public", "protected", "static", "abstract", "namespace", "declare",
  // Rust
  "fn", "pub", "mod", "use", "struct", "impl", "trait", "match", "mut", "ref",
  "move", "loop", "where", "crate", "self", "Self", "unsafe", "extern", "dyn",
  "Some", "None", "Ok", "Err",
  // Python
  "def", "elif", "lambda", "pass", "raise", "with", "yield", "global", "nonlocal",
  "assert", "del", "and", "or", "not", "is", "True", "False",
  // Go / C / Java
  "package", "func", "chan", "defer", "go", "range", "select", "map", "nil",
  "include", "define", "ifdef", "endif", "pragma", "sizeof", "typedef", "auto",
  "final", "throws", "synchronized", "volatile", "boolean", "int", "float",
  "double", "char", "string", "number", "bool", "u8", "u16", "u32", "u64",
  "usize", "i32", "i64", "f32", "f64", "str", "Vec", "Option", "Result",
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

const readQuoted = (line: string, start: number, quote: string): number => {
  let i = start + 1;
  while (i < line.length) {
    if (line[i] === "\\" && i + 1 < line.length) {
      i += 2;
      continue;
    }
    if (line[i] === quote) {
      return i + 1;
    }
    i += 1;
  }
  return line.length;
};

const tokenizeShellLine = (line: string): CodeToken[] => {
  const tokens: CodeToken[] = [];
  let i = 0;
  let expectingCmd = true;

  while (i < line.length) {
    const ch = line[i];

    // Whitespace
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      pushToken(tokens, "plain", line.slice(i, j));
      i = j;
      continue;
    }

    // Comment
    if (ch === "#" && (i === 0 || /\s/.test(line[i - 1]))) {
      pushToken(tokens, "comment", line.slice(i));
      break;
    }

    // Prompt symbol `$`
    if (expectingCmd && ch === "$" && (i + 1 < line.length && /\s/.test(line[i + 1]))) {
      pushToken(tokens, "comment", "$");
      i += 1;
      continue;
    }

    // Strings
    if (ch === '"' || ch === "'" || ch === "`") {
      const end = readQuoted(line, i, ch);
      pushToken(tokens, "string", line.slice(i, end));
      i = end;
      expectingCmd = false;
      continue;
    }

    // Operators that start a new command
    if (line.startsWith("&&", i) || line.startsWith("||", i) || ch === "|" || ch === ";") {
      const len = (line.startsWith("&&", i) || line.startsWith("||", i)) ? 2 : 1;
      pushToken(tokens, "keyword", line.slice(i, i + len));
      i += len;
      expectingCmd = true;
      continue;
    }

    // Env variable $VAR / ${VAR}
    if (ch === "$") {
      const m = line.slice(i).match(/^\$(?:\{[^}]+\}|[A-Za-z_]\w*)/);
      if (m) {
        pushToken(tokens, "tag", m[0]);
        i += m[0].length;
        expectingCmd = false;
        continue;
      }
    }

    // Word token
    let j = i;
    while (j < line.length && !/[\s|;&"'`]/.test(line[j])) j += 1;
    const word = line.slice(i, j);
    if (expectingCmd) {
      // Handle `FOO=bar cmd` env assignments
      if (/^[A-Za-z_]\w*=/.test(word)) {
        const eq = word.indexOf("=");
        pushToken(tokens, "tag", word.slice(0, eq));
        pushToken(tokens, "plain", "=");
        pushToken(tokens, "string", word.slice(eq + 1));
      } else {
        pushToken(tokens, "keyword", word);
        expectingCmd = false;
      }
    } else if (/^-{1,2}[A-Za-z0-9][\w-]*$/.test(word)) {
      pushToken(tokens, "flag", word);
    } else if (/^\d+(?:\.\d+)?$/.test(word)) {
      pushToken(tokens, "number", word);
    } else {
      // Subcommand right after git/npm/cargo/docker/kubectl
      const prevNonSpace = [...tokens].reverse().find((t) => t.text.trim().length > 0);
      if (
        prevNonSpace?.kind === "keyword" &&
        /^(?:git|npm|pnpm|yarn|cargo|docker|kubectl|brew|gh|uv)$/i.test(prevNonSpace.text) &&
        /^[a-z][\w-]*$/i.test(word)
      ) {
        pushToken(tokens, "keyword", word);
      } else {
        pushToken(tokens, "plain", word);
      }
    }
    i = j;
  }

  return tokens;
};

const tokenizeJsonLine = (line: string): CodeToken[] => {
  const tokens: CodeToken[] = [];
  let i = 0;
  while (i < line.length) {
    const ch = line[i];
    if (ch === '"') {
      const end = readQuoted(line, i, '"');
      const rest = line.slice(end);
      const isKey = /^\s*:/.test(rest);
      pushToken(tokens, isKey ? "function" : "string", line.slice(i, end));
      i = end;
      continue;
    }
    const num = line.slice(i).match(/^-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/);
    if (num && (i === 0 || !/[A-Za-z0-9_]/.test(line[i - 1]))) {
      pushToken(tokens, "number", num[0]);
      i += num[0].length;
      continue;
    }
    const kw = line.slice(i).match(/^(?:true|false|null)\b/);
    if (kw && (i === 0 || !/[A-Za-z0-9_]/.test(line[i - 1]))) {
      pushToken(tokens, "keyword", kw[0]);
      i += kw[0].length;
      continue;
    }
    pushToken(tokens, "plain", ch);
    i += 1;
  }
  return tokens;
};

const tokenizeHtmlLine = (line: string): CodeToken[] => {
  const tokens: CodeToken[] = [];
  let i = 0;
  while (i < line.length) {
    if (line.startsWith("<!--", i)) {
      const end = line.indexOf("-->", i + 4);
      const sliceEnd = end >= 0 ? end + 3 : line.length;
      pushToken(tokens, "comment", line.slice(i, sliceEnd));
      i = sliceEnd;
      continue;
    }
    if (line[i] === "<") {
      const tagMatch = line.slice(i).match(/^<\/?[A-Za-z][\w:-]*/);
      if (tagMatch) {
        pushToken(tokens, "tag", tagMatch[0]);
        i += tagMatch[0].length;
        // Scan attributes until `>`
        while (i < line.length && line[i] !== ">") {
          const ch = line[i];
          if (ch === '"' || ch === "'") {
            const end = readQuoted(line, i, ch);
            pushToken(tokens, "string", line.slice(i, end));
            i = end;
            continue;
          }
          const attr = line.slice(i).match(/^[A-Za-z_:][\w:.-]*(?=\s*=)/);
          if (attr) {
            pushToken(tokens, "function", attr[0]);
            i += attr[0].length;
            continue;
          }
          if (line.startsWith("/>", i)) {
            pushToken(tokens, "tag", "/>");
            i += 2;
            break;
          }
          pushToken(tokens, "plain", ch);
          i += 1;
        }
        if (i < line.length && line[i] === ">") {
          pushToken(tokens, "tag", ">");
          i += 1;
        }
        continue;
      }
    }
    pushToken(tokens, "plain", line[i]);
    i += 1;
  }
  return tokens;
};

const tokenizeGeneralLine = (
  line: string,
  lang: CodeLangId,
  state: { inBlockComment: boolean }
): CodeToken[] => {
  const tokens: CodeToken[] = [];
  const isSql = lang === "sql";
  const isCss = lang === "css";
  const usesHashComment = lang === "python" || lang === "yaml" || lang === "toml";
  let i = 0;

  while (i < line.length) {
    if (state.inBlockComment) {
      const end = line.indexOf("*/", i);
      if (end >= 0) {
        pushToken(tokens, "comment", line.slice(i, end + 2));
        i = end + 2;
        state.inBlockComment = false;
      } else {
        pushToken(tokens, "comment", line.slice(i));
        break;
      }
      continue;
    }

    const ch = line[i];

    // Line comments
    if (!isSql && line.startsWith("//", i)) {
      pushToken(tokens, "comment", line.slice(i));
      break;
    }
    if (isSql && line.startsWith("--", i)) {
      pushToken(tokens, "comment", line.slice(i));
      break;
    }
    if (usesHashComment && ch === "#") {
      pushToken(tokens, "comment", line.slice(i));
      break;
    }

    // Block comment start
    if (line.startsWith("/*", i)) {
      const end = line.indexOf("*/", i + 2);
      if (end >= 0) {
        pushToken(tokens, "comment", line.slice(i, end + 2));
        i = end + 2;
      } else {
        pushToken(tokens, "comment", line.slice(i));
        state.inBlockComment = true;
        break;
      }
      continue;
    }

    // Strings
    if (ch === '"' || ch === "'" || ch === "`") {
      const end = readQuoted(line, i, ch);
      pushToken(tokens, "string", line.slice(i, end));
      i = end;
      continue;
    }

    // CSS custom properties / at-rules / hex colors
    if (isCss) {
      const atRule = line.slice(i).match(/^@[a-z-]+/i);
      if (atRule) {
        pushToken(tokens, "keyword", atRule[0]);
        i += atRule[0].length;
        continue;
      }
      const cssVar = line.slice(i).match(/^--[a-zA-Z0-9_-]+/);
      if (cssVar) {
        pushToken(tokens, "function", cssVar[0]);
        i += cssVar[0].length;
        continue;
      }
      const hex = line.slice(i).match(/^#[0-9a-fA-F]{3,8}\b/);
      if (hex) {
        pushToken(tokens, "number", hex[0]);
        i += hex[0].length;
        continue;
      }
    }

    // Decorators / annotations / C preprocessor
    if ((ch === "@" || (lang === "c" && ch === "#")) && /[A-Za-z_]/.test(line[i + 1] ?? "")) {
      const m = line.slice(i).match(/^[@#][A-Za-z_]\w*/);
      if (m) {
        pushToken(tokens, "tag", m[0]);
        i += m[0].length;
        continue;
      }
    }

    // TOML section headers `[table]`
    if (lang === "toml" && i === 0 && /^\s*\[[\w.-]+\]\s*$/.test(line)) {
      pushToken(tokens, "tag", line);
      break;
    }

    // Numbers
    if (/\d/.test(ch) && (i === 0 || !/[A-Za-z0-9_]/.test(line[i - 1]))) {
      const num = line.slice(i).match(/^(?:0x[0-9a-fA-F_]+|\d[\d_]*(?:\.[\d_]+)?(?:[eE][+-]?\d+)?(?:px|rem|em|%|ms|s|deg|vh|vw)?)/);
      if (num) {
        pushToken(tokens, "number", num[0]);
        i += num[0].length;
        continue;
      }
    }

    // Identifiers / keywords / function calls / YAML/CSS keys
    if (/[A-Za-z_$]/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_$-]/.test(line[j])) {
        // Only allow hyphen inside CSS/YAML identifiers
        if (line[j] === "-" && !isCss && lang !== "yaml" && lang !== "toml") break;
        j += 1;
      }
      const word = line.slice(i, j);
      const after = line.slice(j);

      if (lang === "rust" && after.startsWith("!")) {
        pushToken(tokens, "tag", `${word}!`);
        i = j + 1;
        continue;
      }
      if (isSql && SQL_KEYWORDS.has(word.toLowerCase())) {
        pushToken(tokens, "keyword", word);
      } else if (!isSql && !isCss && (lang === "yaml" || lang === "toml") && /^\s*[:=]/.test(after)) {
        pushToken(tokens, "function", word);
      } else if (isCss && /^\s*:/.test(after) && !/^\s*::/.test(after)) {
        pushToken(tokens, "function", word);
      } else if (!isCss && GENERAL_KEYWORDS.has(word)) {
        pushToken(tokens, "keyword", word);
      } else if (/^\s*\(/.test(after)) {
        pushToken(tokens, "function", word);
      } else {
        pushToken(tokens, "plain", word);
      }
      i = j;
      continue;
    }

    pushToken(tokens, "plain", ch);
    i += 1;
  }

  return tokens;
};

export const highlightCode = (code: string, filePath?: string): HighlightedResult => {
  const language = detectCodeLanguage(code, filePath);
  const rawLines = code.split(/\r?\n/);
  const lineCount = rawLines.length;

  const tooLarge =
    code.length > MAX_HIGHLIGHT_CHARS ||
    lineCount > MAX_HIGHLIGHT_LINES ||
    rawLines.some((line) => line.length > MAX_SINGLE_LINE_CHARS);

  if (tooLarge || language.id === "markdown") {
    return {
      language,
      lines: rawLines.map((line) => [{ kind: "plain", text: line }]),
      lineCount,
      highlighted: false,
    };
  }

  const state = { inBlockComment: false };
  const lines = rawLines.map((line) => {
    if (!line) return [];
    if (language.id === "shell") return tokenizeShellLine(line);
    if (language.id === "json") return tokenizeJsonLine(line);
    if (language.id === "html") return tokenizeHtmlLine(line);
    return tokenizeGeneralLine(line, language.id, state);
  });

  return {
    language,
    lines,
    lineCount,
    highlighted: true,
  };
};
