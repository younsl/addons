import { useState, type ReactNode } from "react";

import { CopyButton, Icon } from "./ui";

const TOKEN = /("(?:\\.|[^"\\])*")(?=(\s*:)?)|\b(?:true|false|null)\b|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g;

function tokenClass(token: string, isString: boolean, isKey: boolean): string {
  if (isKey) return "syn-key";
  if (isString) return "syn-string";
  return /^[tfn]/.test(token) ? "syn-literal" : "syn-number";
}

function highlight(line: string): ReactNode[] {
  const out: ReactNode[] = [];
  let end = 0;
  for (const m of line.matchAll(TOKEN)) {
    if (m.index > end) out.push(line.slice(end, m.index));
    out.push(
      <span key={m.index} className={tokenClass(m[0], m[1] !== undefined, m[2] !== undefined)}>
        {m[0]}
      </span>,
    );
    end = m.index + m[0].length;
  }
  if (end < line.length) out.push(line.slice(end));
  return out;
}

export function SpecViewer({ spec }: { spec: unknown }) {
  const [open, setOpen] = useState(false);
  const text = JSON.stringify(spec, null, 2);
  const lines = text.split("\n");
  return (
    <section className="card spec">
      <button type="button" className="disclosure spec-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="chevron" size={14} />
        <span className="section-title">Spec</span>
        <span className="muted small">{lines.length} lines</span>
      </button>
      {open && (
        <div className="code">
          <div className="code-scroll" tabIndex={0} role="region" aria-label="Spec">
            <pre>
              {lines.map((line, i) => (
                <span key={i} className="code-line">
                  <span className="line-number" aria-hidden="true">
                    {i + 1}
                  </span>
                  <code>{highlight(line)}</code>
                </span>
              ))}
            </pre>
          </div>
          <CopyButton value={text} label="Copy spec" />
        </div>
      )}
    </section>
  );
}
