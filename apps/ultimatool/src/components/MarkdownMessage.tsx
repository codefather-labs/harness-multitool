import { useState, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Check, Copy, FileCode } from "lucide-react";

interface CodeBlockProps {
  language?: string;
  code: string;
}

function CodeBlock({ language, code }: CodeBlockProps) {
  const [copied, setCopied] = useState(false);

  const handleCopy = async () => {
    try {
      await navigator.clipboard?.writeText(code);
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="md-code-block">
      <div className="md-code-header">
        <span className="mono">{language || "code"}</span>
        <button
          type="button"
          className="md-copy-btn"
          onClick={handleCopy}
          aria-label="Copy code"
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre>
        <code className="mono">{code}</code>
      </pre>
    </div>
  );
}

interface Props {
  content: string;
}

export function MarkdownMessage({ content }: Props) {
  return (
    <div className="md-body">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          pre({ children }) {
            return <>{children}</>;
          },
          code({ className, children, ...rest }) {
            const match = /language-([\w-]+)/.exec(className || "");
            const raw = String(children ?? "");
            const isBlock = Boolean(match) || raw.includes("\n");
            if (isBlock) {
              return <CodeBlock language={match?.[1]} code={raw.replace(/\n$/, "")} />;
            }
            return (
              <code className="md-inline-code mono" {...rest}>
                {children}
              </code>
            );
          },
          a({ href, children }: { href?: string; children?: ReactNode }) {
            const url = href ?? "";
            if (url.startsWith("file://")) {
              return (
                <span className="md-file-ref mono" title={url.replace(/^file:\/\//, "")}>
                  <FileCode size={11} />
                  {children}
                </span>
              );
            }
            return (
              <a href={url} target="_blank" rel="noreferrer" className="md-link">
                {children}
              </a>
            );
          },
        }}
      >
        {content}
      </ReactMarkdown>
    </div>
  );
}
