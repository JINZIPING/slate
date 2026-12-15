import { Fragment, type ReactNode } from "react";
import { ChevronRight } from "lucide-react";

interface MarkdownPreviewProps {
  content: string;
}

interface FrontmatterField {
  key: string;
  value: string;
}

function splitFrontmatter(raw: string): {
  fields: FrontmatterField[];
  body: string;
} {
  const normalized = raw.replace(/\r\n/g, "\n");
  const lines = normalized.split("\n");
  if (lines.length < 3 || lines[0].trim() !== "---") {
    return { fields: [], body: normalized };
  }

  let endIdx = -1;
  for (let i = 1; i < lines.length; i++) {
    const trimmed = lines[i].trim();
    if (trimmed === "---" || trimmed === "...") {
      endIdx = i;
      break;
    }
  }

  if (endIdx === -1) {
    return { fields: [], body: normalized };
  }

  const fmLines = lines.slice(1, endIdx);
  const fields: FrontmatterField[] = [];

  for (let i = 0; i < fmLines.length; i++) {
    const line = fmLines[i];
    if (!line.trim() || line.trim().startsWith("#")) continue;

    const match = /^([A-Za-z0-9_.-]+)\s*:\s*(.*)$/.exec(line);
    if (match) {
      const key = match[1];
      let val = match[2].trim();

      // Handle YAML block scalars or indented continuation lines
      if (val === "|" || val === ">" || val === "|-" || val === ">-" || val === "") {
        const cont: string[] = [];
        while (i + 1 < fmLines.length && (/^\s+/.test(fmLines[i + 1]) || fmLines[i + 1].trim() === "")) {
          const next = fmLines[i + 1];
          if (next.trim() === "") {
            if (cont.length > 0) cont.push("");
            i++;
            continue;
          }
          cont.push(next.trim().replace(/^-\s+/, "• "));
          i++;
        }
        if (cont.length > 0) {
          val = cont.join("\n").trim();
        } else if (val === "|" || val === ">" || val === "|-" || val === ">-") {
          val = "";
        }
      } else {
        // Strip matching surrounding quotes
        if (
          (val.startsWith('"') && val.endsWith('"') && val.length >= 2) ||
          (val.startsWith("'") && val.endsWith("'") && val.length >= 2)
        ) {
          val = val.slice(1, -1);
        }
      }

      fields.push({ key, value: val });
    } else if (fields.length > 0) {
      // Continuation of previous field
      const prev = fields[fields.length - 1];
      prev.value = prev.value ? `${prev.value} ${line.trim()}` : line.trim();
    }
  }

  const body = lines.slice(endIdx + 1).join("\n");
  return { fields, body };
}

function isSafeHttpUrl(url: string): boolean {
  return /^https?:\/\/\S+$/i.test(url.trim());
}

function renderInline(text: string, keyPrefix: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let i = 0;
  let tokenIdx = 0;
  let plainBuf = "";

  const flushPlain = () => {
    if (plainBuf.length > 0) {
      nodes.push(plainBuf);
      plainBuf = "";
    }
  };

  while (i < text.length) {
    // Inline code: `...`
    if (text[i] === "`") {
      const end = text.indexOf("`", i + 1);
      if (end !== -1 && end > i + 1) {
        flushPlain();
        nodes.push(
          <code
            key={`${keyPrefix}-c-${tokenIdx++}`}
            className="rounded bg-neutral-200/80 px-1.5 py-0.5 font-mono text-[0.85em] text-neutral-900 dark:bg-neutral-800 dark:text-neutral-100"
          >
            {text.slice(i + 1, end)}
          </code>,
        );
        i = end + 1;
        continue;
      }
    }

    // Link: [label](url)
    if (text[i] === "[") {
      const closeBracket = text.indexOf("]", i + 1);
      if (closeBracket !== -1 && text[closeBracket + 1] === "(") {
        const closeParen = text.indexOf(")", closeBracket + 2);
        if (closeParen !== -1) {
          const label = text.slice(i + 1, closeBracket);
          const url = text.slice(closeBracket + 2, closeParen).trim();
          if (isSafeHttpUrl(url)) {
            flushPlain();
            nodes.push(
              <a
                key={`${keyPrefix}-a-${tokenIdx++}`}
                href={url}
                target="_blank"
                rel="noopener noreferrer"
                className="text-accent-600 underline decoration-accent-600/40 underline-offset-2 hover:text-accent-700 dark:text-accent-400 dark:decoration-accent-400/40 dark:hover:text-accent-300"
              >
                {renderInline(label, `${keyPrefix}-a-${tokenIdx}`)}
              </a>,
            );
            i = closeParen + 1;
            continue;
          }
        }
      }
    }

    // Bold: **...**
    if (text[i] === "*" && text[i + 1] === "*") {
      const end = text.indexOf("**", i + 2);
      if (end !== -1 && end > i + 2) {
        flushPlain();
        nodes.push(
          <strong key={`${keyPrefix}-b-${tokenIdx++}`} className="font-semibold">
            {renderInline(text.slice(i + 2, end), `${keyPrefix}-b-${tokenIdx}`)}
          </strong>,
        );
        i = end + 2;
        continue;
      }
    }

    // Italic: *...* (single asterisk, not followed by space or asterisk)
    if (text[i] === "*" && text[i + 1] !== "*" && text[i + 1] !== " ") {
      const end = text.indexOf("*", i + 1);
      if (end !== -1 && end > i + 1 && text[end - 1] !== " ") {
        flushPlain();
        nodes.push(
          <em key={`${keyPrefix}-i-${tokenIdx++}`} className="italic">
            {renderInline(text.slice(i + 1, end), `${keyPrefix}-i-${tokenIdx}`)}
          </em>,
        );
        i = end + 1;
        continue;
      }
    }

    plainBuf += text[i];
    i++;
  }

  flushPlain();
  return nodes;
}

function isHorizontalRule(line: string): boolean {
  const trimmed = line.trim();
  return /^(-{3,}|\*{3,}|_{3,})$/.test(trimmed);
}

function isBlockStart(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed) return true;
  if (/^#{1,6}\s+/.test(trimmed)) return true;
  if (/^```/.test(trimmed)) return true;
  if (/^>\s?/.test(trimmed)) return true;
  if (isHorizontalRule(trimmed)) return true;
  if (/^[-*+]\s+/.test(trimmed)) return true;
  if (/^\d+\.\s+/.test(trimmed)) return true;
  return false;
}

function renderBlocks(body: string): ReactNode[] {
  const lines = body.split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;
  let blockKey = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    // Blank line
    if (!trimmed) {
      i++;
      continue;
    }

    // Fenced code block
    const fenceMatch = /^```(\S*)/.exec(trimmed);
    if (fenceMatch) {
      const lang = fenceMatch[1];
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !/^```\s*$/.test(lines[i].trim())) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++; // consume closing ```
      blocks.push(
        <div
          key={`code-${blockKey++}`}
          className="my-3 overflow-hidden rounded-lg border border-neutral-200 bg-neutral-100/80 dark:border-neutral-800 dark:bg-neutral-900"
        >
          {lang && (
            <div className="border-b border-neutral-200 px-3 py-1 font-mono text-[11px] text-neutral-500 dark:border-neutral-800 dark:text-neutral-400">
              {lang}
            </div>
          )}
          <pre className="overflow-x-auto p-3 font-mono text-xs leading-relaxed text-neutral-800 dark:text-neutral-200">
            <code>{codeLines.join("\n")}</code>
          </pre>
        </div>,
      );
      continue;
    }

    // Heading (# through ######)
    const headingMatch = /^(#{1,6})\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const text = headingMatch[2].replace(/\s+#+\s*$/, "");
      const key = `h-${blockKey++}`;
      const children = renderInline(text, key);
      if (level === 1) {
        blocks.push(
          <h1
            key={key}
            className="mb-3 mt-5 border-b border-neutral-200 pb-1.5 text-xl font-bold first:mt-0 dark:border-neutral-800"
          >
            {children}
          </h1>,
        );
      } else if (level === 2) {
        blocks.push(
          <h2
            key={key}
            className="mb-2 mt-6 text-lg font-semibold first:mt-0"
          >
            {children}
          </h2>,
        );
      } else if (level === 3) {
        blocks.push(
          <h3 key={key} className="mb-2 mt-4 text-base font-semibold first:mt-0">
            {children}
          </h3>,
        );
      } else {
        blocks.push(
          <h4 key={key} className="mb-1.5 mt-3 text-sm font-semibold first:mt-0">
            {children}
          </h4>,
        );
      }
      i++;
      continue;
    }

    // Horizontal rule
    if (isHorizontalRule(trimmed)) {
      blocks.push(
        <hr
          key={`hr-${blockKey++}`}
          className="my-4 border-neutral-200 dark:border-neutral-800"
        />,
      );
      i++;
      continue;
    }

    // Blockquote
    if (/^>\s?/.test(trimmed)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^>\s?/.test(lines[i].trim())) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i++;
      }
      const key = `bq-${blockKey++}`;
      blocks.push(
        <blockquote
          key={key}
          className="my-3 border-l-3 border-neutral-300 pl-3.5 text-sm italic text-neutral-600 dark:border-neutral-700 dark:text-neutral-400"
        >
          {quoteLines.map((ql, idx) => (
            <Fragment key={`${key}-${idx}`}>
              {idx > 0 && <br />}
              {renderInline(ql, `${key}-${idx}`)}
            </Fragment>
          ))}
        </blockquote>,
      );
      continue;
    }

    // Unordered list
    if (/^\s*[-*+]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*+]\s+/, ""));
        i++;
      }
      const key = `ul-${blockKey++}`;
      blocks.push(
        <ul
          key={key}
          className="my-2.5 list-disc space-y-1 pl-5 text-sm leading-relaxed"
        >
          {items.map((item, idx) => (
            <li key={`${key}-${idx}`}>{renderInline(item, `${key}-${idx}`)}</li>
          ))}
        </ul>,
      );
      continue;
    }

    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+\.\s+/, ""));
        i++;
      }
      const key = `ol-${blockKey++}`;
      blocks.push(
        <ol
          key={key}
          className="my-2.5 list-decimal space-y-1 pl-5 text-sm leading-relaxed"
        >
          {items.map((item, idx) => (
            <li key={`${key}-${idx}`}>{renderInline(item, `${key}-${idx}`)}</li>
          ))}
        </ol>,
      );
      continue;
    }

    // Paragraph
    const paraLines: string[] = [trimmed];
    i++;
    while (i < lines.length && !isBlockStart(lines[i])) {
      paraLines.push(lines[i].trim());
      i++;
    }
    const key = `p-${blockKey++}`;
    blocks.push(
      <p key={key} className="my-2.5 text-sm leading-relaxed">
        {renderInline(paraLines.join(" "), key)}
      </p>,
    );
  }

  return blocks;
}

export function MarkdownPreview({ content }: MarkdownPreviewProps) {
  const { fields, body } = splitFrontmatter(content);
  const blocks = renderBlocks(body);

  return (
    <div className="mx-auto w-full max-w-3xl p-5 text-neutral-900 dark:text-neutral-100">
      {fields.length > 0 && (
        <details className="group mb-5 rounded-lg border border-neutral-200 bg-neutral-50/80 text-xs dark:border-neutral-800 dark:bg-neutral-900/70">
          <summary className="flex cursor-default list-none items-center gap-1.5 px-3 py-2 text-neutral-500 select-none marker:hidden hover:text-neutral-800 dark:text-neutral-400 dark:hover:text-neutral-100 [&::-webkit-details-marker]:hidden">
            <ChevronRight className="h-3 w-3 shrink-0 transition-transform group-open:rotate-90" />
            <span className="font-medium">Frontmatter</span>
            <span className="truncate">
              · {fields.map((field) => field.key).join(", ")}
            </span>
          </summary>
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 px-3 pb-3">
            {fields.map((field, idx) => (
              <Fragment key={`${field.key}-${idx}`}>
                <dt className="font-mono font-medium text-neutral-500 dark:text-neutral-400">
                  {field.key}
                </dt>
                <dd className="whitespace-pre-wrap break-words text-neutral-800 dark:text-neutral-200">
                  {field.value || "—"}
                </dd>
              </Fragment>
            ))}
          </dl>
        </details>
      )}

      {blocks.length > 0 ? (
        <div>{blocks}</div>
      ) : (
        <p className="text-xs italic text-neutral-400">Empty document.</p>
      )}
    </div>
  );
}
