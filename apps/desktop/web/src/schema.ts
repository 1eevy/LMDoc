import { Schema, type MarkSpec, type NodeSpec } from "prosemirror-model";

/**
 * Constrained 14-node Semantic ProseMirror Schema mirroring `crates/lmdoc-ast` 1:1.
 *
 * `table_cell` uses `content: "block+"` and `colwidth` so `prosemirror-tables`
 * (column resizing, cell selection, merge/split, add/delete row/col) works natively;
 * `astBridge.ts` maps cell paragraphs losslessly to/from `lmdoc-ast` cell inlines.
 */
const nodes: Record<string, NodeSpec> = {
  doc: {
    content: "block+",
  },
  heading: {
    attrs: { level: { default: 1 }, align: { default: null } },
    content: "inline*",
    group: "block",
    defining: true,
    parseDOM: [1, 2, 3, 4].map((level) => ({
      tag: `h${level}`,
      getAttrs(dom) {
        const el = dom as HTMLElement;
        return { level, align: el.style.textAlign || null };
      },
    })),
    toDOM(node) {
      const attrs: Record<string, string> = { class: `lmdoc-h${node.attrs.level}` };
      if (node.attrs.align) attrs.style = `text-align:${node.attrs.align}`;
      return [`h${node.attrs.level}`, attrs, 0];
    },
  },
  paragraph: {
    attrs: { align: { default: null } },
    content: "inline*",
    group: "block",
    parseDOM: [
      {
        tag: "p",
        getAttrs(dom) {
          const el = dom as HTMLElement;
          return { align: el.style.textAlign || null };
        },
      },
    ],
    toDOM(node) {
      if (node.attrs.align) {
        return ["p", { style: `text-align:${node.attrs.align}` }, 0];
      }
      return ["p", 0];
    },
  },
  bullet_list: {
    content: "list_item+",
    group: "block",
    parseDOM: [{ tag: "ul" }],
    toDOM() {
      return ["ul", 0];
    },
  },
  ordered_list: {
    attrs: { start: { default: 1 } },
    content: "list_item+",
    group: "block",
    parseDOM: [
      {
        tag: "ol",
        getAttrs(dom) {
          const el = dom as HTMLElement;
          return { start: el.hasAttribute("start") ? Number(el.getAttribute("start")) || 1 : 1 };
        },
      },
    ],
    toDOM(node) {
      return node.attrs.start === 1 ? ["ol", 0] : ["ol", { start: node.attrs.start }, 0];
    },
  },
  list_item: {
    content: "block+",
    defining: true,
    parseDOM: [{ tag: "li" }],
    toDOM() {
      return ["li", 0];
    },
  },
  blockquote: {
    content: "block+",
    group: "block",
    defining: true,
    parseDOM: [{ tag: "blockquote" }],
    toDOM() {
      return ["blockquote", 0];
    },
  },
  callout: {
    attrs: { kind: { default: "note" }, title: { default: null } },
    content: "block+",
    group: "block",
    defining: true,
    toDOM(node) {
      return [
        "aside",
        {
          class: `lmdoc-callout lmdoc-callout-${node.attrs.kind}`,
          "data-title": node.attrs.title ?? "",
        },
        0,
      ];
    },
  },
  code_block: {
    attrs: { language: { default: null } },
    content: "text*",
    marks: "",
    group: "block",
    code: true,
    defining: true,
    parseDOM: [{ tag: "pre", preserveWhitespace: "full" }],
    toDOM(node) {
      return ["pre", { class: "lmdoc-code-block", "data-lang": node.attrs.language ?? "" }, ["code", 0]];
    },
  },
  math_block: {
    attrs: { latex: { default: "" } },
    group: "block",
    atom: true,
    selectable: true,
    toDOM(node) {
      return ["div", { class: "lmdoc-math-block", "data-latex": node.attrs.latex }];
    },
  },
  table: {
    attrs: { caption: { default: null } },
    content: "table_row+",
    group: "block",
    tableRole: "table",
    isolating: true,
    toDOM(node) {
      return [
        "table",
        { class: "lmdoc-table", "data-caption": node.attrs.caption ?? "" },
        ["tbody", 0],
      ];
    },
  },
  table_row: {
    attrs: { is_header: { default: false } },
    content: "(table_cell | table_header)+",
    tableRole: "row",
    toDOM(node) {
      return ["tr", { class: node.attrs.is_header ? "lmdoc-tr-header" : "lmdoc-tr-body" }, 0];
    },
  },
  table_header: {
    attrs: {
      colspan: { default: 1 },
      rowspan: { default: 1 },
      colwidth: { default: null },
      align: { default: "left" },
    },
    content: "block+",
    tableRole: "header_cell",
    isolating: true,
    toDOM(node) {
      const attrs: Record<string, string | number> = {
        style: `text-align:${node.attrs.align}`,
      };
      if (node.attrs.colspan > 1) attrs.colspan = node.attrs.colspan;
      if (node.attrs.rowspan > 1) attrs.rowspan = node.attrs.rowspan;
      return ["th", attrs, 0];
    },
  },
  table_cell: {
    attrs: {
      colspan: { default: 1 },
      rowspan: { default: 1 },
      colwidth: { default: null },
      align: { default: "left" },
    },
    content: "block+",
    tableRole: "cell",
    isolating: true,
    toDOM(node) {
      const attrs: Record<string, string | number> = {
        style: `text-align:${node.attrs.align}`,
      };
      if (node.attrs.colspan > 1) attrs.colspan = node.attrs.colspan;
      if (node.attrs.rowspan > 1) attrs.rowspan = node.attrs.rowspan;
      return ["td", attrs, 0];
    },
  },
  figure: {
    attrs: {
      src: { default: null },
      alt: { default: null },
      caption: { default: null },
      diagram_kind: { default: null },
      diagram_source: { default: null },
      width_pct: { default: null },
      align: { default: null },
    },
    group: "block",
    atom: true,
    selectable: true,
    toDOM(node) {
      return [
        "figure",
        {
          class: "lmdoc-figure",
          "data-diagram": node.attrs.diagram_kind ?? "",
          "data-align": node.attrs.align ?? "center",
        },
      ];
    },
  },
  page_break: {
    group: "block",
    atom: true,
    selectable: true,
    toDOM() {
      return [
        "div",
        { class: "lmdoc-manual-page-break", "data-page-break": "manual" },
        ["span", { class: "lmdoc-manual-page-break-label" }, "手动分页符（Ctrl+Enter）"],
      ];
    },
  },
  text: {
    group: "inline",
  },
  math_inline: {
    attrs: { latex: { default: "" } },
    group: "inline",
    inline: true,
    atom: true,
    selectable: true,
    toDOM(node) {
      return ["span", { class: "lmdoc-math-inline", "data-latex": node.attrs.latex }];
    },
  },
  footnote: {
    attrs: { id: { default: "1" }, content: { default: "" } },
    group: "inline",
    inline: true,
    atom: true,
    selectable: true,
    toDOM(node) {
      return [
        "sup",
        { class: "lmdoc-footnote", title: node.attrs.content ?? "" },
        `[${node.attrs.id}]`,
      ];
    },
  },
  hard_break: {
    inline: true,
    group: "inline",
    selectable: false,
    parseDOM: [{ tag: "br" }],
    toDOM() {
      return ["br"];
    },
  },
};

const marks: Record<string, MarkSpec> = {
  bold: {
    parseDOM: [{ tag: "strong" }, { tag: "b" }],
    toDOM: () => ["strong", 0],
  },
  italic: {
    parseDOM: [{ tag: "em" }, { tag: "i" }],
    toDOM: () => ["em", 0],
  },
  underline: {
    parseDOM: [{ tag: "u" }],
    toDOM: () => ["u", 0],
  },
  strike: {
    parseDOM: [{ tag: "s" }, { tag: "del" }],
    toDOM: () => ["s", 0],
  },
  code: {
    parseDOM: [{ tag: "code" }],
    toDOM: () => ["code", { class: "lmdoc-inline-code" }, 0],
  },
  link: {
    attrs: { href: {}, title: { default: null } },
    inclusive: false,
    parseDOM: [
      {
        tag: "a[href]",
        getAttrs(dom) {
          const el = dom as HTMLElement;
          return { href: el.getAttribute("href") ?? "", title: el.getAttribute("title") };
        },
      },
    ],
    toDOM: (node) => ["a", { href: node.attrs.href, title: node.attrs.title }, 0],
  },
  superscript: {
    parseDOM: [{ tag: "sup" }],
    toDOM: () => ["sup", 0],
  },
  subscript: {
    parseDOM: [{ tag: "sub" }],
    toDOM: () => ["sub", 0],
  },
  text_color: {
    attrs: { color: {} },
    toDOM: (node) => ["span", { style: `color:${node.attrs.color}` }, 0],
  },
  highlight: {
    attrs: { color: { default: "#FEF08A" } },
    toDOM: (node) => ["mark", { style: `background-color:${node.attrs.color}` }, 0],
  },
  font_family: {
    attrs: { family: {} },
    parseDOM: [
      {
        tag: "span[style]",
        getAttrs(dom) {
          const family = (dom as HTMLElement).style.fontFamily;
          return family ? { family } : false;
        },
      },
    ],
    toDOM: (node) => ["span", { style: `font-family:${node.attrs.family}` }, 0],
  },
  font_size: {
    attrs: { size: {} },
    parseDOM: [
      {
        tag: "span[style]",
        getAttrs(dom) {
          const size = (dom as HTMLElement).style.fontSize;
          return size ? { size } : false;
        },
      },
    ],
    toDOM: (node) => ["span", { style: `font-size:${node.attrs.size}` }, 0],
  },
};

export const lmdocSchema = new Schema({ nodes, marks });
