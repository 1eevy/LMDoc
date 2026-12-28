import type { LmBlockNode, LmDocAst, LmInlineNode } from "./astBridge";

/**
 * Serializes a Semantic `LmDocAst` back into clean, normalized Markdown
 * with lossless round-trip preservation of page breaks, hard breaks, captions, and footnotes.
 */
export function astToMarkdown(ast: LmDocAst): string {
  const parts: string[] = [];
  const footnotes = new Map<string, string>();
  for (const block of ast.content ?? []) {
    const md = serializeBlock(block, 0, footnotes);
    if (md.length > 0) parts.push(md);
  }
  if (footnotes.size > 0) {
    const defs: string[] = [];
    for (const [id, content] of footnotes.entries()) {
      if (content.trim()) {
        defs.push(`[^${id}]: ${content.trim()}`);
      }
    }
    if (defs.length > 0) {
      parts.push(defs.join("\n"));
    }
  }
  return parts.join("\n\n").trim() + "\n";
}

function serializeBlock(
  block: LmBlockNode,
  indent: number,
  footnotes: Map<string, string>
): string {
  const pad = "  ".repeat(indent);
  switch (block.type) {
    case "heading": {
      const level = Math.min(4, Math.max(1, Number(block.level ?? 1)));
      return `${"#".repeat(level)} ${serializeInlines(block.content, footnotes)}`;
    }
    case "paragraph":
      return `${pad}${serializeInlines(block.content, footnotes)}`;
    case "bullet_list":
      return (block.items ?? [])
        .map((item: any) => serializeListItem(item.content ?? [], `${pad}- `, indent, footnotes))
        .join("\n");
    case "ordered_list": {
      const start = Number(block.start ?? 1);
      return (block.items ?? [])
        .map((item: any, idx: number) =>
          serializeListItem(item.content ?? [], `${pad}${start + idx}. `, indent, footnotes)
        )
        .join("\n");
    }
    case "blockquote": {
      const inner = (block.content ?? [])
        .map((b: LmBlockNode) => serializeBlock(b, 0, footnotes))
        .join("\n\n");
      return inner
        .split("\n")
        .map((line: string) => `> ${line}`)
        .join("\n");
    }
    case "callout": {
      const kind = String(block.kind ?? "note").toUpperCase();
      const title = block.title ? ` ${String(block.title)}` : "";
      const inner = (block.content ?? [])
        .map((b: LmBlockNode) => serializeBlock(b, 0, footnotes))
        .join("\n\n");
      const body = inner
        .split("\n")
        .map((line: string) => `> ${line}`)
        .join("\n");
      return `> [!${kind}]${title}\n${body}`;
    }
    case "code_block": {
      const lang = block.language ? String(block.language) : "";
      const code = String(block.code ?? "");
      const backtickRuns = code.match(/`+/g);
      const maxRun = backtickRuns ? Math.max(...backtickRuns.map((s) => s.length)) : 0;
      const fence = "`".repeat(Math.max(3, maxRun + 1));
      return `${fence}${lang}\n${code}\n${fence}`;
    }
    case "math_block":
      return `$$\n${String(block.latex ?? "").trim()}\n$$`;
    case "table": {
      const rows: any[] = block.rows ?? [];
      if (rows.length === 0) return "";
      const lines: string[] = [];
      if (block.caption) {
        lines.push(String(block.caption), "");
      }
      rows.forEach((row, rIdx) => {
        const cells = (row.cells ?? []).map((c: any) =>
          escapePipesOutsideMath(serializeInlines(c.content ?? [], footnotes)).replace(/\n/g, "<br>")
        );
        lines.push(`| ${cells.join(" | ")} |`);
        if (rIdx === 0) {
          const aligns = (row.cells ?? []).map((c: any) => {
            if (c.align === "center") return ":---:";
            if (c.align === "right") return "---:";
            return "---";
          });
          lines.push(`| ${aligns.join(" | ")} |`);
        }
      });
      return lines.join("\n");
    }
    case "figure": {
      if (block.diagram_kind === "mermaid" && block.diagram_source) {
        const cap = block.caption ? `\n\n${String(block.caption)}` : "";
        return `\`\`\`mermaid\n${String(block.diagram_source).trim()}\n\`\`\`${cap}`;
      }
      if (block.diagram_kind === "svg" && block.diagram_source) {
        const cap = block.caption ? `\n\n${String(block.caption)}` : "";
        return `\`\`\`svg\n${String(block.diagram_source).trim()}\n\`\`\`${cap}`;
      }
      const alt = String(block.alt ?? block.caption ?? "image").replace(/\]/g, "\\]");
      const rawSrc = String(block.src ?? "");
      const safeSrc = /[\s()]/.test(rawSrc) ? `<${rawSrc}>` : rawSrc;
      const cap = block.caption ? `\n\n${String(block.caption)}` : "";
      return `![${alt}](${safeSrc})${cap}`;
    }
    case "page_break":
      return "\\pagebreak";
    default:
      return "";
  }
}

function serializeListItem(
  blocks: LmBlockNode[],
  marker: string,
  indent: number,
  footnotes: Map<string, string>
): string {
  if (blocks.length === 0) return marker.trimEnd();
  const [first, ...rest] = blocks;
  const firstText =
    first.type === "paragraph"
      ? serializeInlines(first.content, footnotes)
      : serializeBlock(first, 0, footnotes);
  const lines = [`${marker}${firstText}`];
  for (const child of rest) {
    lines.push(serializeBlock(child, indent + 1, footnotes));
  }
  return lines.join("\n");
}

const MARK_ORDER: Record<string, number> = {
  code: 0,
  superscript: 1,
  subscript: 1,
  underline: 2,
  highlight: 3,
  strike: 4,
  italic: 5,
  bold: 6,
  link: 7,
};

function serializeInlines(
  inlines: LmInlineNode[] = [],
  footnotes: Map<string, string>
): string {
  return inlines
    .map((node) => {
      if (node.type === "math_inline") {
        return `$${String(node.latex ?? "").trim()}$`;
      }
      if (node.type === "hard_break") {
        return "<br>";
      }
      if (node.type === "footnote") {
        const id = String(node.id ?? "1");
        if (node.content && !footnotes.has(id)) {
          footnotes.set(id, String(node.content));
        }
        return `[^${id}]`;
      }
      if (node.type !== "text") return "";
      let text = String(node.text ?? "");
      // Always apply `code` innermost before `bold`/`italic`/`link` so literal `**` never leaks inside backticks
      const orderedMarks = [...(node.marks ?? [])].sort(
        (a, b) => (MARK_ORDER[a.type] ?? 5) - (MARK_ORDER[b.type] ?? 5)
      );
      for (const mark of orderedMarks) {
        switch (mark.type) {
          case "code":
            text = wrapInlineCode(text);
            break;
          case "bold":
            text = `**${text}**`;
            break;
          case "italic":
            text = `*${text}*`;
            break;
          case "strike":
            text = `~~${text}~~`;
            break;
          case "highlight":
            text = `==${text}==`;
            break;
          case "underline":
            text = `<u>${text}</u>`;
            break;
          case "superscript":
            text = `<sup>${text}</sup>`;
            break;
          case "subscript":
            text = `<sub>${text}</sub>`;
            break;
          case "link":
            text = `[${text}](${String(mark.href ?? "")})`;
            break;
        }
      }
      return text;
    })
    .join("");
}

function wrapInlineCode(text: string): string {
  const runs = text.match(/`+/g);
  const maxRun = runs ? Math.max(...runs.map((r) => r.length)) : 0;
  const fence = "`".repeat(maxRun + 1);
  const needsPad =
    text.startsWith("`") ||
    text.endsWith("`") ||
    (text.startsWith(" ") && text.endsWith(" ") && text.trim().length > 0);
  return needsPad ? `${fence} ${text} ${fence}` : `${fence}${text}${fence}`;
}

function escapePipesOutsideMath(cell: string): string {
  if (!cell.includes("|")) return cell;
  let out = "";
  let inMath = false;
  let inCode = false;
  for (let i = 0; i < cell.length; i++) {
    const ch = cell[i];
    if (ch === "`" && !inMath) {
      inCode = !inCode;
      out += ch;
    } else if (ch === "$" && !inCode) {
      let bs = 0;
      for (let k = i - 1; k >= 0 && cell[k] === "\\"; k--) bs++;
      if (bs % 2 === 0) inMath = !inMath;
      out += ch;
    } else if (ch === "|" && !inMath && !inCode) {
      out += "\\|";
    } else {
      out += ch;
    }
  }
  return out;
}

function escapeHtmlAttr(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export interface StandaloneHtmlOptions {
  paper?: {
    width_mm: number;
    height_mm: number;
    margin_top_mm: number;
    margin_bottom_mm: number;
    margin_left_mm: number;
    margin_right_mm: number;
  };
  extraCss?: string;
  lineHeightOverride?: string;
  firstLineIndentOverride?: string;
  inlineCodeBox?: boolean;
}

/**
 * Wraps rendered editor HTML into a self-contained, print-ready A4 HTML document
 * suitable for both standalone `.html` export and direct headless/WebKit PDF rendering.
 */
export function buildStandaloneHtml(
  title: string,
  editorInnerHtml: string,
  themeCss: string,
  threeLine: boolean,
  numbering: string,
  options?: StandaloneHtmlOptions
): string {
  const safeTitle = escapeHtmlAttr(title);
  const safeNumbering = escapeHtmlAttr(numbering);
  const p = options?.paper ?? {
    width_mm: 210,
    height_mm: 297,
    margin_top_mm: 25.4,
    margin_bottom_mm: 25.4,
    margin_left_mm: 25.4,
    margin_right_mm: 25.4,
  };
  const overrideRules = [
    options?.lineHeightOverride ? `--lmdoc-body-line-height: ${options.lineHeightOverride};` : "",
    options?.firstLineIndentOverride ? `--lmdoc-body-indent: ${options.firstLineIndentOverride};` : "",
  ]
    .filter(Boolean)
    .join(" ");

  return `<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>${safeTitle}</title>
  <style>
    ${options?.extraCss ?? ""}
    ${themeCss}
    @page {
      size: ${p.width_mm}mm ${p.height_mm}mm;
      margin: ${p.margin_top_mm}mm ${p.margin_right_mm}mm ${p.margin_bottom_mm}mm ${p.margin_left_mm}mm;
    }
    html, body {
      margin: 0;
      padding: 0;
      background: #e5e7eb;
      font-family: var(--lmdoc-font-body, "Times New Roman", "Songti SC", "SimSun", serif);
      -webkit-print-color-adjust: exact;
      print-color-adjust: exact;
    }
    body { padding: 24px; }
    .lmdoc-a4-sheet {
      width: var(--lmdoc-paper-width, ${p.width_mm}mm);
      min-height: var(--lmdoc-paper-height, ${p.height_mm}mm);
      margin: 0 auto;
      padding: var(--lmdoc-margin-top, ${p.margin_top_mm}mm) var(--lmdoc-margin-right, ${p.margin_right_mm}mm) var(--lmdoc-margin-bottom, ${p.margin_bottom_mm}mm) var(--lmdoc-margin-left, ${p.margin_left_mm}mm);
      background: #fff;
      box-shadow: 0 6px 24px rgba(15, 23, 42, 0.12);
      font-size: var(--lmdoc-body-size, 10.5pt);
      line-height: var(--lmdoc-body-line-height, 1.5);
      color: var(--lmdoc-body-color, #1a1a1a);
      box-sizing: border-box;
      ${overrideRules}
    }
    .lmdoc-a4-sheet p { text-indent: var(--lmdoc-body-indent, 2em); margin: 0 0 6pt; text-align: justify; }
    .lmdoc-a4-sheet p[style*="text-align: center"],
    .lmdoc-a4-sheet p[style*="text-align:center"],
    .lmdoc-a4-sheet p[style*="text-align: right"],
    .lmdoc-a4-sheet p[style*="text-align:right"] { text-indent: 0; }
    .lmdoc-a4-sheet h1, .lmdoc-a4-sheet h2, .lmdoc-a4-sheet h3, .lmdoc-a4-sheet h4 {
      text-indent: 0;
      font-family: var(--lmdoc-font-heading, "PingFang SC", "Microsoft YaHei", sans-serif);
      break-after: avoid;
      page-break-after: avoid;
    }
    .lmdoc-a4-sheet h1[data-heading-num]:not([data-heading-num=""])::before,
    .lmdoc-a4-sheet h2[data-heading-num]:not([data-heading-num=""])::before,
    .lmdoc-a4-sheet h3[data-heading-num]:not([data-heading-num=""])::before,
    .lmdoc-a4-sheet h4[data-heading-num]:not([data-heading-num=""])::before {
      content: attr(data-heading-num);
    }
    .lmdoc-a4-sheet blockquote {
      margin: 8pt 0;
      padding: 4pt 12pt;
      border-left: 3pt solid #94a3b8;
      color: #334155;
      background: #f8fafc;
    }
    .lmdoc-a4-sheet code {
      font-family: var(--lmdoc-font-mono, "SFMono-Regular", Consolas, monospace);
      font-size: 1em;
      background: transparent;
      padding: 0 0.08em;
      border-radius: 0;
    }
    .lmdoc-a4-sheet[data-inline-code-box="true"] code {
      font-size: 1em;
      background: var(--lmdoc-code-bg, #f1f5f9);
      padding: 1px 4px;
      border-radius: 3px;
    }
    .lmdoc-a4-sheet .lmdoc-math-inline .katex { font-size: 1em; }
    .lmdoc-a4-sheet .lmdoc-math-block { text-align: center; margin: 10pt 0; break-inside: avoid; page-break-inside: avoid; }
    .lmdoc-table { width: 100%; border-collapse: collapse; margin: 10pt 0; font-size: 9.5pt; table-layout: auto; }
    .lmdoc-table[data-caption]:not([data-caption=""])::before {
      content: attr(data-caption);
      display: table-caption;
      caption-side: top;
      text-align: center;
      font-weight: 600;
      font-size: 9.5pt;
      color: #1e293b;
      margin-bottom: 5pt;
    }
    .lmdoc-table thead { display: table-header-group; }
    .lmdoc-table tr { break-inside: avoid; page-break-inside: avoid; }
    .lmdoc-table th, .lmdoc-table td { padding: 5px 7px; border: 1px solid #cbd5e1; vertical-align: middle; word-break: break-word; overflow-wrap: anywhere; }
    .lmdoc-table .lmdoc-math-inline .katex { white-space: normal; font-size: 0.96em; }
    .lmdoc-table p, li p, blockquote p, .lmdoc-callout p { text-indent: 0; margin: 0; }
    .lmdoc-a4-sheet[data-three-line="true"] .lmdoc-table { border-top: 1.5pt solid #000; border-bottom: 1.5pt solid #000; }
    .lmdoc-a4-sheet[data-three-line="true"] .lmdoc-table th, .lmdoc-a4-sheet[data-three-line="true"] .lmdoc-table td { border: none; }
    .lmdoc-a4-sheet[data-three-line="true"] .lmdoc-table tr.lmdoc-tr-header th { border-bottom: 0.75pt solid #000; }
    .lmdoc-code-block, .lmdoc-a4-sheet pre {
      background: var(--lmdoc-code-bg, #f8fafc);
      border: 1px solid var(--lmdoc-code-border, #e2e8f0);
      border-radius: 5px;
      padding: 8px 12px;
      overflow-x: auto;
      font-family: var(--lmdoc-font-code, "SFMono-Regular", Consolas, monospace);
      font-size: 9pt;
      line-height: 1.45;
      white-space: pre-wrap;
      word-break: break-word;
      break-inside: avoid;
      page-break-inside: avoid;
    }
    .lmdoc-a4-sheet pre code { background: transparent; padding: 0; font-size: inherit; }
    .lmdoc-callout {
      border-left: 3pt solid #2563eb;
      background: #eff6ff;
      padding: 8pt 12pt;
      margin: 8pt 0;
      border-radius: 3px;
      break-inside: avoid;
      page-break-inside: avoid;
    }
    .lmdoc-callout::before {
      content: attr(data-title);
      display: block;
      font-weight: 700;
      margin-bottom: 4pt;
      color: #1d4ed8;
    }
    .lmdoc-callout[data-title=""]::before { display: none; }
    .lmdoc-callout-tip { border-left-color: #059669; background: #ecfdf5; }
    .lmdoc-callout-tip::before { color: #047857; }
    .lmdoc-callout-warning { border-left-color: #d97706; background: #fffbeb; }
    .lmdoc-callout-warning::before { color: #b45309; }
    .lmdoc-callout-important { border-left-color: #7c3aed; background: #f5f3ff; }
    .lmdoc-callout-important::before { color: #6d28d9; }
    .lmdoc-figure { text-align: center; margin: 10pt 0; break-inside: avoid; page-break-inside: avoid; }
    .lmdoc-figure[data-align="left"] { text-align: left; }
    .lmdoc-figure[data-align="center"] { text-align: center; }
    .lmdoc-figure[data-align="right"] { text-align: right; }
    .lmdoc-figure-img-wrap { display: inline-block; max-width: 100%; position: relative; }
    .lmdoc-figure-img-wrap[data-sized="true"] img { width: 100%; }
    .lmdoc-figure img, .lmdoc-figure svg { max-width: 100%; height: auto; }
    .lmdoc-page-break { break-before: page; page-break-before: always; height: 0; margin: 0; padding: 0; border: 0; }
    .lmdoc-page-break-widget, .lmdoc-figure-toolbar, .lmdoc-figure-resize-handle, .lmdoc-figure-size-badge, .lmdoc-table-toolbar, .lmdoc-math-hint { display: none !important; }
    @media print {
      html, body { background: #fff !important; padding: 0 !important; margin: 0 !important; }
      .lmdoc-a4-sheet {
        box-shadow: none !important;
        width: 100% !important;
        max-width: none !important;
        min-height: auto !important;
        margin: 0 !important;
        padding: 0 !important;
      }
    }
  </style>
</head>
<body>
  <article class="lmdoc-a4-sheet" data-three-line="${threeLine ? "true" : "false"}" data-numbering="${safeNumbering}" data-inline-code-box="${options?.inlineCodeBox ? "true" : "false"}">
    ${editorInnerHtml}
  </article>
</body>
</html>`;
}
