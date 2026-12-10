import { describe, expect, it } from "vitest";
import { detectCodeLanguage, highlightCode } from "./codeHighlight";

describe("codeHighlight", () => {
  it("detects common languages by heuristics and file extension", () => {
    expect(detectCodeLanguage('git switch -c feat/pins\ngit commit -m "init"').id).toBe("shell");
    expect(detectCodeLanguage('{"name": "tiez", "version": 2, "enabled": true}').id).toBe("json");
    expect(detectCodeLanguage("SELECT id, content FROM clipboard_history WHERE is_pinned = 1;").id).toBe("sql");
    expect(detectCodeLanguage("pub fn inspect_file(path: &str) -> bool {\n  println!(\"{}\", path);\n  true\n}").id).toBe("rust");
    expect(detectCodeLanguage("def greet(name):\n    return f'hi {name}'").id).toBe("python");
    expect(detectCodeLanguage("interface Entry { id: number; content: string; }").id).toBe("typescript");
    expect(detectCodeLanguage("const x = 1;", "/tmp/script.py").id).toBe("python");
  });

  it("tokenizes shell commands, flags, strings, and JSON keys cleanly", () => {
    const shell = highlightCode('git commit -m "feat: desktop pins"');
    expect(shell.highlighted).toBe(true);
    expect(shell.language.label).toBe("Shell");
    const kinds = shell.lines[0].map((t) => [t.kind, t.text]);
    expect(kinds).toContainEqual(["keyword", "git"]);
    expect(kinds).toContainEqual(["keyword", "commit"]);
    expect(kinds).toContainEqual(["flag", "-m"]);
    expect(kinds).toContainEqual(["string", '"feat: desktop pins"']);

    const json = highlightCode('{"count": 42, "ok": true}');
    expect(json.highlighted).toBe(true);
    const jsonTokens = json.lines[0];
    expect(jsonTokens).toContainEqual({ kind: "function", text: '"count"' });
    expect(jsonTokens).toContainEqual({ kind: "number", text: "42" });
    expect(jsonTokens).toContainEqual({ kind: "keyword", text: "true" });
  });

  it("skips highlighting gracefully for oversized or minified lines", () => {
    const minified = `const a = "${"x".repeat(2000)}";`;
    const result = highlightCode(minified);
    expect(result.highlighted).toBe(false);
    expect(result.lineCount).toBe(1);
    expect(result.lines[0]).toEqual([{ kind: "plain", text: minified }]);
  });
});
