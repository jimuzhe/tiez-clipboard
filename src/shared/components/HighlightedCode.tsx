import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Check, Copy, WrapText } from "lucide-react";
import { highlightCode } from "../lib/codeHighlight";

interface HighlightedCodeProps {
  code: string;
  filePath?: string;
  language: string;
  onCopy?: (text: string) => void;
  showHeader?: boolean;
  truncatedHint?: string;
}

const HighlightedCode = memo(({
  code,
  filePath,
  language,
  onCopy,
  showHeader = true,
  truncatedHint,
}: HighlightedCodeProps) => {
  const [wrapLines, setWrapLines] = useState(true);
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setCopied(false);
    if (copyTimerRef.current) {
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
  }, [code, filePath]);

  useEffect(() => () => {
    if (copyTimerRef.current) clearTimeout(copyTimerRef.current);
  }, []);

  const result = useMemo(() => highlightCode(code, filePath), [code, filePath]);
  const showLineNumbers = result.lineCount > 1;

  const labels = language === "en"
    ? {
        lines: `${result.lineCount} ${result.lineCount === 1 ? "line" : "lines"}`,
        wrap: wrapLines ? "Disable line wrap" : "Enable line wrap",
        copy: copied ? "Copied" : "Copy code",
      }
    : language === "tw"
      ? {
          lines: `${result.lineCount} 行`,
          wrap: wrapLines ? "取消自動換行" : "開啟自動換行",
          copy: copied ? "已複製" : "複製程式碼",
        }
      : {
          lines: `${result.lineCount} 行`,
          wrap: wrapLines ? "取消自动换行" : "开启自动换行",
          copy: copied ? "已复制" : "复制代码",
        };

  const handleCopy = () => {
    if (!onCopy) return;
    onCopy(code);
    setCopied(true);
    if (copyTimerRef.current) clearTimeout(copyTimerRef.current);
    copyTimerRef.current = setTimeout(() => {
      setCopied(false);
      copyTimerRef.current = null;
    }, 1200);
  };

  return (
    <div className="detail-code-card">
      {showHeader && (
        <div className="detail-code-header">
          <div className="detail-code-meta">
            <span className="detail-code-lang">{result.language.label}</span>
            <span className="detail-code-lines">{labels.lines}</span>
          </div>
          <div className="detail-code-tools">
            <button
              type="button"
              className={`detail-code-tool${wrapLines ? " is-active" : ""}`}
              title={labels.wrap}
              aria-label={labels.wrap}
              aria-pressed={wrapLines}
              onClick={() => setWrapLines((prev) => !prev)}
            >
              <WrapText size={13} aria-hidden="true" />
            </button>
            {onCopy && (
              <button
                type="button"
                className={`detail-code-tool${copied ? " is-copied" : ""}`}
                title={labels.copy}
                aria-label={labels.copy}
                onClick={handleCopy}
              >
                {copied ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
              </button>
            )}
          </div>
        </div>
      )}
      <div className={`detail-code-scroll${wrapLines ? " is-wrap" : ""}`}>
        <pre className="detail-code-pre">
          <code>
            {result.lines.map((tokens, lineIdx) => (
              <span className="detail-code-line" key={lineIdx}>
                {showLineNumbers && (
                  <span className="detail-code-gutter" aria-hidden="true">
                    {lineIdx + 1}
                  </span>
                )}
                <span className="detail-code-line-text">
                  {tokens.length === 0 ? "\n" : tokens.map((tok, tokIdx) => (
                    tok.kind === "plain"
                      ? tok.text
                      : <span key={tokIdx} className={`tok-${tok.kind}`}>{tok.text}</span>
                  ))}
                  {tokens.length > 0 && lineIdx < result.lines.length - 1 ? "\n" : ""}
                </span>
              </span>
            ))}
          </code>
        </pre>
      </div>
      {truncatedHint && (
        <div className="detail-code-footer">{truncatedHint}</div>
      )}
    </div>
  );
});

HighlightedCode.displayName = "HighlightedCode";

export default HighlightedCode;
