import { Node as PMNode } from "prosemirror-model";
import { lmdocSchema } from "./schema.ts";

/**
 * Bidirectional Rust `lmdoc-ast` JSON <-> ProseMirror `Node` bridge.
 *
 * Guarantees the single-source-of-truth contract:
 * Rust Cleaner -> `LmDocAst` -> ProseMirror Editor -> `LmDocAst` -> Rust DOCX/PDF Exporter.
 */
export interface LmDocMeta {
  title?: string;
  author?: string;
  theme_id?: string;
}

export interface LmDocAst {
  type: "doc";
  meta?: LmDocMeta;
  content: LmBlockNode[];
}

export type LmBlockNode = Record<string, any>;
export type LmInlineNode = Record<string, any>;

export function astToProseMirrorDoc(ast: LmDocAst): PMNode {
  const pmBlocks = (ast.content ?? []).map(convertBlockToPM);
  return lmdocSchema.node(
    "doc",
    null,
    pmBlocks.length > 0 ? pmBlocks : [lmdocSchema.node("paragraph")]
  );
}

export function proseMirrorDocToAst(doc: PMNode, meta?: LmDocMeta): LmDocAst {
  const content: LmBlockNode[] = [];
  doc.forEach((child) => {
    const block = convertPMBlockToAst(child);
    if (block) content.push(block);
  });
  const out: LmDocAst = { type: "doc", content };
  if (meta && (meta.title || meta.author || meta.theme_id)) {
    out.meta = { ...meta };
  }
  return out;
}

function convertBlockToPM(block: LmBlockNode): PMNode {
  switch (block.type) {
    case "heading":
      return lmdocSchema.node(
        "heading",
        {
          level: Math.min(4, Math.max(1, block.level ?? 1)),
          align: block.align ?? null,
        },
        convertInlinesToPM(block.content)
      );
    case "paragraph":
      return lmdocSchema.node(
        "paragraph",
        { align: block.align ?? null },
        convertInlinesToPM(block.content)
      );
    case "bullet_list": {
      const rawItems = Array.isArray(block.items) && block.items.length > 0 ? block.items : [{ content: [] }];
      return lmdocSchema.node(
        "bullet_list",
        null,
        rawItems.map((item: any) =>
          lmdocSchema.node(
            "list_item",
            null,
            item?.content?.length ? item.content.map(convertBlockToPM) : [lmdocSchema.node("paragraph")]
          )
        )
      );
    }
    case "ordered_list": {
      const rawItems = Array.isArray(block.items) && block.items.length > 0 ? block.items : [{ content: [] }];
      return lmdocSchema.node(
        "ordered_list",
        { start: block.start ?? 1 },
        rawItems.map((item: any) =>
          lmdocSchema.node(
            "list_item",
            null,
            item?.content?.length ? item.content.map(convertBlockToPM) : [lmdocSchema.node("paragraph")]
          )
        )
      );
    }
    case "blockquote":
      return lmdocSchema.node(
        "blockquote",
        null,
        block.content?.length ? block.content.map(convertBlockToPM) : [lmdocSchema.node("paragraph")]
      );
    case "callout":
      return lmdocSchema.node(
        "callout",
        { kind: block.kind ?? "note", title: block.title ?? null },
        block.content?.length ? block.content.map(convertBlockToPM) : [lmdocSchema.node("paragraph")]
      );
    case "code_block":
      return lmdocSchema.node(
        "code_block",
        { language: block.language ?? null },
        block.code ? [lmdocSchema.text(block.code)] : []
      );
    case "math_block":
      return lmdocSchema.node("math_block", { latex: block.latex ?? "" });
    case "table": {
      const rawRows = Array.isArray(block.rows) ? block.rows : [];
      if (rawRows.length === 0) {
        return lmdocSchema.node("paragraph");
      }
      return lmdocSchema.node(
        "table",
        { caption: block.caption ?? null },
        rawRows.map((row: any) => {
          const isHeader = Boolean(row?.is_header);
          const cellType = isHeader ? "table_header" : "table_cell";
          const rawCells = Array.isArray(row?.cells) && row.cells.length > 0
            ? row.cells
            : [{ colspan: 1, rowspan: 1, align: "left", content: [] }];
          return lmdocSchema.node(
            "table_row",
            { is_header: isHeader },
            rawCells.map((cell: any) =>
              lmdocSchema.node(
                cellType,
                {
                  colspan: cell?.colspan ?? 1,
                  rowspan: cell?.rowspan ?? 1,
                  align: cell?.align ?? "left",
                },
                [lmdocSchema.node("paragraph", null, convertInlinesToPM(cell?.content))]
              )
            )
          );
        })
      );
    }
    case "figure":
      return lmdocSchema.node("figure", {
        src: block.src ?? null,
        alt: block.alt ?? null,
        caption: block.caption ?? null,
        diagram_kind: block.diagram_kind ?? null,
        diagram_source: block.diagram_source ?? null,
        width_pct: typeof block.width_pct === "number" ? block.width_pct : null,
        align: block.align ?? null,
      });
    case "page_break":
      return lmdocSchema.node("page_break");
    default:
      return lmdocSchema.node("paragraph");
  }
}

function convertInlinesToPM(inlines: LmInlineNode[] = []): PMNode[] {
  const out: PMNode[] = [];
  for (const node of inlines) {
    if (node.type === "text" && node.text) {
      const marks = (node.marks ?? [])
        .map((m: any) => {
          const markType = lmdocSchema.marks[m.type];
          if (!markType) return null;
          const { type: _omit, ...attrs } = m;
          return markType.create(Object.keys(attrs).length > 0 ? attrs : undefined);
        })
        .filter(Boolean);
      out.push(lmdocSchema.text(node.text, marks));
    } else if (node.type === "math_inline") {
      out.push(lmdocSchema.node("math_inline", { latex: node.latex ?? "" }));
    } else if (node.type === "footnote") {
      out.push(
        lmdocSchema.node("footnote", {
          id: node.id ?? "1",
          content: node.content ?? "",
        })
      );
    } else if (node.type === "hard_break") {
      out.push(lmdocSchema.node("hard_break"));
    }
  }
  return out;
}

function convertPMBlockToAst(node: PMNode): LmBlockNode | null {
  switch (node.type.name) {
    case "heading":
      return {
        type: "heading",
        level: node.attrs.level ?? 1,
        align: node.attrs.align ?? undefined,
        content: convertPMInlinesToAst(node),
      };
    case "paragraph":
      return {
        type: "paragraph",
        align: node.attrs.align ?? undefined,
        content: convertPMInlinesToAst(node),
      };
    case "bullet_list": {
      const items: { content: LmBlockNode[] }[] = [];
      node.forEach((li) => {
        const inner: LmBlockNode[] = [];
        li.forEach((b) => {
          const conv = convertPMBlockToAst(b);
          if (conv) inner.push(conv);
        });
        items.push({ content: inner });
      });
      return { type: "bullet_list", items };
    }
    case "ordered_list": {
      const items: { content: LmBlockNode[] }[] = [];
      node.forEach((li) => {
        const inner: LmBlockNode[] = [];
        li.forEach((b) => {
          const conv = convertPMBlockToAst(b);
          if (conv) inner.push(conv);
        });
        items.push({ content: inner });
      });
      return { type: "ordered_list", start: node.attrs.start ?? 1, items };
    }
    case "blockquote": {
      const content: LmBlockNode[] = [];
      node.forEach((b) => {
        const conv = convertPMBlockToAst(b);
        if (conv) content.push(conv);
      });
      return { type: "blockquote", content };
    }
    case "callout": {
      const content: LmBlockNode[] = [];
      node.forEach((b) => {
        const conv = convertPMBlockToAst(b);
        if (conv) content.push(conv);
      });
      return {
        type: "callout",
        kind: node.attrs.kind ?? "note",
        title: node.attrs.title ?? undefined,
        content,
      };
    }
    case "code_block":
      return {
        type: "code_block",
        language: node.attrs.language ?? undefined,
        code: node.textContent,
      };
    case "math_block":
      return {
        type: "math_block",
        latex: node.attrs.latex ?? "",
      };
    case "table": {
      const rows: any[] = [];
      node.forEach((row) => {
        const cells: any[] = [];
        let allHeader = row.childCount > 0;
        row.forEach((cell) => {
          if (cell.type.name !== "table_header") allHeader = false;
          const inlines: LmInlineNode[] = [];
          cell.forEach((blockChild, _offset, idx) => {
            if (idx > 0 && inlines.length > 0) {
              inlines.push({ type: "hard_break" });
            }
            flattenBlockToInlines(blockChild, inlines);
          });
          cells.push({
            colspan: cell.attrs.colspan ?? 1,
            rowspan: cell.attrs.rowspan ?? 1,
            align: cell.attrs.align ?? "left",
            content: inlines,
          });
        });
        rows.push({
          is_header: allHeader || Boolean(row.attrs.is_header),
          cells,
        });
      });
      return {
        type: "table",
        caption: node.attrs.caption ?? undefined,
        rows,
      };
    }
    case "figure":
      return {
        type: "figure",
        src: node.attrs.src ?? null,
        alt: node.attrs.alt ?? undefined,
        caption: node.attrs.caption ?? undefined,
        diagram_kind: node.attrs.diagram_kind ?? undefined,
        diagram_source: node.attrs.diagram_source ?? undefined,
        width_pct: typeof node.attrs.width_pct === "number" ? node.attrs.width_pct : undefined,
        align: node.attrs.align ?? undefined,
      };
    case "page_break":
      return { type: "page_break" };
    default:
      return null;
  }
}

/** Recursively flattens any ProseMirror block inside a table cell into inline AST nodes without dropping text. */
function flattenBlockToInlines(node: PMNode, out: LmInlineNode[]): void {
  if (node.type.name === "paragraph" || node.type.name === "heading") {
    out.push(...convertPMInlinesToAst(node));
    return;
  }
  if (node.type.name === "math_block") {
    out.push({ type: "math_inline", latex: node.attrs.latex ?? "" });
    return;
  }
  if (node.type.name === "code_block") {
    if (node.textContent) {
      out.push({ type: "text", text: node.textContent, marks: [{ type: "code" }] });
    }
    return;
  }
  node.forEach((child, _offset, idx) => {
    if (idx > 0 && out.length > 0) {
      out.push({ type: "hard_break" });
    }
    if (node.type.name === "bullet_list") {
      out.push({ type: "text", text: "• " });
    } else if (node.type.name === "ordered_list") {
      out.push({ type: "text", text: `${(node.attrs.start ?? 1) + idx}. ` });
    }
    flattenBlockToInlines(child, out);
  });
}

function convertPMInlinesToAst(parent: PMNode): LmInlineNode[] {
  const out: LmInlineNode[] = [];
  parent.forEach((child) => {
    if (child.isText && child.text) {
      const marks = child.marks.map((m) => {
        const obj: Record<string, unknown> = { type: m.type.name };
        for (const [k, v] of Object.entries(m.attrs)) {
          if (v !== null && v !== undefined) obj[k] = v;
        }
        return obj;
      });
      out.push(
        marks.length > 0
          ? { type: "text", text: child.text, marks }
          : { type: "text", text: child.text }
      );
    } else if (child.type.name === "math_inline") {
      out.push({ type: "math_inline", latex: child.attrs.latex ?? "" });
    } else if (child.type.name === "footnote") {
      out.push({
        type: "footnote",
        id: child.attrs.id ?? "1",
        content: child.attrs.content ?? "",
      });
    } else if (child.type.name === "hard_break") {
      out.push({ type: "hard_break" });
    }
  });
  return out;
}

/** Built-in rich demo AST for initial onboarding in the desktop app. */
export const DEMO_AST: LmDocAst = {
  type: "doc",
  meta: {
    title: "微磁学多物理场仿真报告",
    theme_id: "academic",
  },
  content: [
    {
      type: "heading",
      level: 1,
      content: [{ type: "text", text: "微磁学多物理场仿真报告" }],
    },
    {
      type: "paragraph",
      content: [
        { type: "text", text: "在高性能稀土永磁设计中，体系总自由能满足 " },
        { type: "math_inline", latex: String.raw`E_{\text{total}} = E_{\text{ex}} + E_{\text{anis}} + E_{\text{demag}}` },
        { type: "text", text: "，双击任意公式即可弹出实时精修面板。在顶部工具栏可一键切换" },
        { type: "text", text: "学术论文 / 公文 / 技术报告", marks: [{ type: "bold" }] },
        { type: "text", text: "版式。" },
      ],
    },
    {
      type: "math_block",
      latex: String.raw`\frac{\partial \mathbf{m}}{\partial t} = -\frac{\gamma}{1 + \alpha^2} \left( \mathbf{m} \times \mathbf{H}_{\text{eff}} \right)`,
    },
    {
      type: "callout",
      kind: "tip",
      title: "实时闭环提示",
      content: [
        {
          type: "paragraph",
          content: [
            {
              type: "text",
              text: "直接 Ctrl/⌘+V 粘贴大模型回答即可触发 Rust 五段清洗；可在顶部「清洗」菜单调整策略并重洗，导出 DOCX 时保留原生 OMML 公式与三线表。",
            },
          ],
        },
      ],
    },
    {
      type: "heading",
      level: 2,
      content: [{ type: "text", text: "性能对比三线表" }],
    },
    {
      type: "table",
      caption: "表 1：LMDoc 与传统导出方案对比",
      rows: [
        {
          is_header: true,
          cells: [
            { colspan: 1, rowspan: 1, align: "left", content: [{ type: "text", text: "指标" }] },
            { colspan: 1, rowspan: 1, align: "center", content: [{ type: "text", text: "传统脚本" }] },
            { colspan: 1, rowspan: 1, align: "center", content: [{ type: "text", text: "LMDoc 原生引擎" }] },
          ],
        },
        {
          is_header: false,
          cells: [
            { colspan: 1, rowspan: 1, align: "left", content: [{ type: "text", text: "公式可编辑性" }] },
            { colspan: 1, rowspan: 1, align: "center", content: [{ type: "text", text: "位图不可编辑" }] },
            { colspan: 1, rowspan: 1, align: "center", content: [{ type: "text", text: "原生 OMML 双击编辑", marks: [{ type: "bold" }] }] },
          ],
        },
        {
          is_header: false,
          cells: [
            { colspan: 1, rowspan: 1, align: "left", content: [{ type: "text", text: "范数表达式" }] },
            { colspan: 1, rowspan: 1, align: "center", content: [{ type: "text", text: "表格易劈裂" }] },
            { colspan: 1, rowspan: 1, align: "center", content: [{ type: "math_inline", latex: String.raw`\|x\|_2 \leq 1` }] },
          ],
        },
      ],
    },
    {
      type: "figure",
      src: null,
      alt: "LMDoc 架构流程图",
      caption: "图 1：LMDoc 五层闭环管线",
      diagram_kind: "mermaid",
      diagram_source: "graph LR\n  A[大模型脏文本] --> B[Rust 清洗器]\n  B --> C[Semantic AST]\n  C --> D[A4 精排 / 原生 DOCX]",
    },
  ],
};
