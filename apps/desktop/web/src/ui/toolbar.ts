import { setBlockType, toggleMark } from "prosemirror-commands";
import { redo, undo } from "prosemirror-history";
import type { MarkType } from "prosemirror-model";
import type { EditorState } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { localizeThemeName, t } from "../i18n";
import {
  indentListItem,
  outdentListItem,
  toggleBulletList,
  toggleOrderedList,
} from "../plugins/listCommands";
import { lmdocSchema } from "../schema";

export interface WordTypographyOverrides {
  lineHeight: string;
  firstLineIndent: string;
}

export interface WordToolbarActions {
  onNewDocument: () => void;
  onImportMarkdown: () => void;
  onPasteClean: () => void;
  onAlignFromMarkdown: () => void;
  onExportDocx: () => void;
  onExportPdf: () => void;
  onInsertImage: () => void;
  onFindReplace: () => void;
  onThemeChange: (presetId: string) => void;
  onOpenThemeManager: () => void;
  onTypographyChange: (patch: Partial<WordTypographyOverrides>) => void;
  initialThemeId: string;
}

export interface MarkdownToolbarActions {
  onNewDocument: () => void;
  onImportMarkdown: () => void;
  onSaveMarkdown: () => void;
  onPasteClean: () => void;
  onExportDocx: () => void;
  onExportPdf: () => void;
  onInsertRemoteImage: () => void;
  onFindReplace: () => void;
}

const activeChecks: { btn: HTMLButtonElement; check: (state: EditorState) => boolean }[] = [];
let themeSelectEl: HTMLSelectElement | null = null;
let headingSelectEl: HTMLSelectElement | null = null;
let fontSelectEl: HTMLSelectElement | null = null;
let sizeSelectEl: HTMLSelectElement | null = null;
let colorSelectEl: HTMLSelectElement | null = null;
let lineHeightSelectEl: HTMLSelectElement | null = null;
let indentToggleBtn: HTMLButtonElement | null = null;
let currentIndentEnabled = true;

function isMarkActive(state: EditorState, type: MarkType): boolean {
  const { from, $from, to, empty } = state.selection;
  if (empty) {
    return Boolean(type.isInSet(state.storedMarks || $from.marks()));
  }
  return state.doc.rangeHasMark(from, to, type);
}

function getActiveMarkAttr(state: EditorState, type: MarkType, attr: string): string {
  const { from, $from, to, empty } = state.selection;
  if (empty) {
    const found = type.isInSet(state.storedMarks || $from.marks());
    return found ? String(found.attrs[attr] ?? "") : "";
  }
  let foundVal = "";
  state.doc.nodesBetween(from, to, (node) => {
    if (foundVal || !node.isText) return;
    const m = type.isInSet(node.marks);
    if (m && m.attrs[attr]) {
      foundVal = String(m.attrs[attr]);
    }
  });
  return foundVal;
}

function applyInlineMark(
  view: EditorView,
  markType: MarkType,
  attrs: Record<string, unknown> | null
): void {
  const { state, dispatch } = view;
  const { from, to, empty } = state.selection;
  if (!attrs) {
    if (empty) {
      dispatch(state.tr.removeStoredMark(markType));
    } else {
      dispatch(state.tr.removeMark(from, to, markType));
    }
    return;
  }
  const mark = markType.create(attrs);
  if (empty) {
    dispatch(state.tr.addStoredMark(mark));
  } else {
    dispatch(state.tr.addMark(from, to, mark));
  }
}

function isInsideNode(state: EditorState, nodeName: string): boolean {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type.name === nodeName) return true;
  }
  return false;
}

function getCurrentBlockAlign(state: EditorState): string | null {
  const parent = state.selection.$from.parent;
  if (parent.type === lmdocSchema.nodes.paragraph || parent.type === lmdocSchema.nodes.heading) {
    return (parent.attrs.align as string | null) ?? null;
  }
  return null;
}

function setBlockAlign(view: EditorView, align: "left" | "center" | "right" | "justify"): void {
  const { state, dispatch } = view;
  const { from, to } = state.selection;
  let tr = state.tr;
  let changed = false;
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (node.type === lmdocSchema.nodes.paragraph || node.type === lmdocSchema.nodes.heading) {
      const nextAlign = node.attrs.align === align ? null : align;
      tr = tr.setNodeMarkup(pos, undefined, { ...node.attrs, align: nextAlign });
      changed = true;
    }
  });
  if (changed) dispatch(tr);
}

function applyTextColor(view: EditorView, color: string): void {
  applyInlineMark(view, lmdocSchema.marks.text_color, color ? { color } : null);
}

export function updateToolbarState(view: EditorView): void {
  for (const entry of activeChecks) {
    entry.btn.classList.toggle("is-active", entry.check(view.state));
  }
  if (headingSelectEl) {
    const parent = view.state.selection.$from.parent;
    if (parent.type === lmdocSchema.nodes.heading) {
      headingSelectEl.value = `h${parent.attrs.level ?? 1}`;
    } else {
      headingSelectEl.value = "p";
    }
  }
  if (fontSelectEl) {
    fontSelectEl.value = getActiveMarkAttr(view.state, lmdocSchema.marks.font_family, "family");
  }
  if (sizeSelectEl) {
    sizeSelectEl.value = getActiveMarkAttr(view.state, lmdocSchema.marks.font_size, "size");
  }
  if (colorSelectEl) {
    colorSelectEl.value = getActiveMarkAttr(view.state, lmdocSchema.marks.text_color, "color");
  }
}

const THEME_MANAGE_SENTINEL = "__manage_themes__";
let lastSelectedThemeId = "academic";

export function updateToolbarTheme(presetId: string): void {
  lastSelectedThemeId = presetId;
  if (themeSelectEl) {
    themeSelectEl.value = presetId;
  }
}

export function updateToolbarThemes(
  themes: { id: string; name: string }[],
  activeId: string
): void {
  lastSelectedThemeId = activeId;
  if (!themeSelectEl) return;
  themeSelectEl.innerHTML = "";
  for (const item of themes) {
    const opt = document.createElement("option");
    opt.value = item.id;
    const displayName = localizeThemeName(item.id, item.name);
    opt.textContent = t(`主题：${displayName}`, `Theme: ${displayName}`);
    if (item.id === activeId) opt.selected = true;
    themeSelectEl.appendChild(opt);
  }
  const manageOpt = document.createElement("option");
  manageOpt.value = THEME_MANAGE_SENTINEL;
  manageOpt.textContent = t("管理 / 自定义主题…", "Manage / Custom Themes…");
  themeSelectEl.appendChild(manageOpt);
  themeSelectEl.value = activeId;
}

export function syncWordTypographyControls(defaultHasIndent: boolean): void {
  if (lineHeightSelectEl) lineHeightSelectEl.value = "";
  currentIndentEnabled = defaultHasIndent;
  if (indentToggleBtn) {
    indentToggleBtn.classList.toggle("is-active", currentIndentEnabled);
  }
}

export function insertPageBreak(view: EditorView): boolean {
  const { state, dispatch } = view;
  const pb = lmdocSchema.nodes.page_break.create();
  const tr = state.tr.replaceSelectionWith(pb).scrollIntoView();
  dispatch(tr);
  return true;
}

export function insertDefaultTable(view: EditorView): boolean {
  const { state, dispatch } = view;
  const makeCell = (isHeader: boolean, text: string) =>
    lmdocSchema.nodes[isHeader ? "table_header" : "table_cell"].create(
      { colspan: 1, rowspan: 1, align: "left" },
      lmdocSchema.nodes.paragraph.create(null, text ? lmdocSchema.text(text) : undefined)
    );

  const headerRow = lmdocSchema.nodes.table_row.create({ is_header: true }, [
    makeCell(true, t("列 1", "Col 1")),
    makeCell(true, t("列 2", "Col 2")),
    makeCell(true, t("列 3", "Col 3")),
  ]);
  const bodyRow1 = lmdocSchema.nodes.table_row.create({ is_header: false }, [
    makeCell(false, ""),
    makeCell(false, ""),
    makeCell(false, ""),
  ]);
  const bodyRow2 = lmdocSchema.nodes.table_row.create({ is_header: false }, [
    makeCell(false, ""),
    makeCell(false, ""),
    makeCell(false, ""),
  ]);

  const table = lmdocSchema.nodes.table.create(
    { caption: t("表：新建数据表", "Table: New Table") },
    [headerRow, bodyRow1, bodyRow2]
  );
  dispatch(state.tr.replaceSelectionWith(table).scrollIntoView());
  return true;
}

export function insertDefaultMermaid(view: EditorView): boolean {
  const { state, dispatch } = view;
  const fig = lmdocSchema.nodes.figure.create({
    src: null,
    alt: t("流程图", "Flowchart"),
    caption: t("图：新建流程图", "Figure: New Flowchart"),
    diagram_kind: "mermaid",
    diagram_source: t(
      "graph LR\n  A[输入] --> B[处理]\n  B --> C[输出]",
      "graph LR\n  A[Input] --> B[Process]\n  B --> C[Output]"
    ),
  });
  dispatch(state.tr.replaceSelectionWith(fig).scrollIntoView());
  return true;
}

export function clearInlineFormatting(view: EditorView): boolean {
  const { state, dispatch } = view;
  const { from, to, empty } = state.selection;
  let tr = state.tr;
  if (empty) {
    tr = tr.setStoredMarks([]);
  } else {
    for (const markType of Object.values(lmdocSchema.marks)) {
      tr = tr.removeMark(from, to, markType);
    }
  }
  dispatch(tr);
  return true;
}

function makeSep(): HTMLSpanElement {
  const sep = document.createElement("span");
  sep.className = "lmdoc-toolbar-sep";
  return sep;
}

function makeButton(
  label: string,
  title: string,
  onClick: () => void,
  variant: "default" | "accent" | "primary" = "default",
  extraClass = ""
): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  const baseClass =
    variant === "primary"
      ? "lmdoc-toolbar-btn lmdoc-toolbar-btn-primary"
      : variant === "accent"
        ? "lmdoc-toolbar-btn lmdoc-toolbar-btn-accent"
        : "lmdoc-toolbar-btn";
  btn.className = extraClass ? `${baseClass} ${extraClass}` : baseClass;
  btn.textContent = label;
  btn.title = title;
  btn.onmousedown = (e) => {
    e.preventDefault();
    onClick();
  };
  return btn;
}

function makeSelect(
  title: string,
  options: [string, string][],
  onChange: (val: string) => void,
  initialValue = ""
): HTMLSelectElement {
  const sel = document.createElement("select");
  sel.className = "lmdoc-toolbar-select";
  sel.title = title;
  for (const [val, label] of options) {
    const opt = document.createElement("option");
    opt.value = val;
    opt.textContent = label;
    if (val === initialValue) opt.selected = true;
    sel.appendChild(opt);
  }
  sel.onchange = () => onChange(sel.value);
  return sel;
}

/**
 * Mounts the Word-focused WYSIWYG formatting ribbon for A4 layout mode:
 * workflow actions front-left, followed by Word-style heading/font/size/line-height,
 * inline style & text color, paragraph alignment & first-line indent, and formal insertions.
 */
export function mountWordToolbar(
  container: HTMLElement,
  view: EditorView,
  actions: WordToolbarActions
): void {
  container.innerHTML = "";
  activeChecks.length = 0;

  const runAndFocus = (fn: () => void) => {
    fn();
    updateToolbarState(view);
    view.focus();
  };

  // 1. High-frequency workflow actions front-left
  container.append(
    makeButton(t("新建", "New"), t("新建空白文档 (⌘/Ctrl+N)", "New Blank Document (⌘/Ctrl+N)"), actions.onNewDocument),
    makeButton(t("导入 MD", "Open MD"), t("导入 Markdown / 文本文件并清洗 (⌘/Ctrl+O)", "Import Markdown / Text File & Clean (⌘/Ctrl+O)"), actions.onImportMarkdown),
    makeButton(t("粘贴清洗", "Paste & Clean"), t("读取剪贴板并一键清洗精排", "Read Clipboard, Clean & Format"), actions.onPasteClean, "accent"),
    makeButton(t("对齐 MD", "Sync MD"), t("放弃精排修改，重新与 Markdown 源码对齐", "Discard WYSIWYG Edits & Sync from Markdown"), actions.onAlignFromMarkdown),
    makeButton(t("导出 Word", "Export Word"), t("导出原生 Word 文档 (.docx) (⌘/Ctrl+⇧+E)", "Export Native Word (.docx) (⌘/Ctrl+Shift+E)"), actions.onExportDocx, "primary"),
    makeButton(t("导出 PDF", "Export PDF"), t("独立高速导出 PDF (.pdf) (⌘/Ctrl+⇧+P)", "Export Standalone PDF (.pdf) (⌘/Ctrl+Shift+P)"), actions.onExportPdf)
  );

  lastSelectedThemeId = actions.initialThemeId;
  themeSelectEl = makeSelect(
    t("一键切换排版主题或进入主题管理", "Switch Document Theme or Open Theme Manager"),
    [
      ["academic", t("主题：学术论文", "Theme: Academic Paper")],
      ["official", t("主题：标准公文", "Theme: Official Document")],
      ["tech_report", t("主题：技术报告", "Theme: Technical Report")],
      [THEME_MANAGE_SENTINEL, t("管理 / 自定义主题…", "Manage / Custom Themes…")],
    ],
    (val) => {
      if (val === THEME_MANAGE_SENTINEL) {
        if (themeSelectEl) themeSelectEl.value = lastSelectedThemeId;
        actions.onOpenThemeManager();
        return;
      }
      lastSelectedThemeId = val;
      actions.onThemeChange(val);
    },
    actions.initialThemeId
  );
  container.append(themeSelectEl, makeSep());

  // 2. Undo / Redo
  container.append(
    makeButton(t("撤销", "Undo"), t("撤销 (⌘/Ctrl+Z)", "Undo (⌘/Ctrl+Z)"), () => runAndFocus(() => undo(view.state, view.dispatch))),
    makeButton(t("重做", "Redo"), t("重做 (⌘/Ctrl+Y)", "Redo (⌘/Ctrl+Y)"), () => runAndFocus(() => redo(view.state, view.dispatch))),
    makeSep()
  );

  // 3. Word-style Paragraph Style + Font + Size + Line Height
  headingSelectEl = makeSelect(
    t("段落样式 / 标题层级", "Paragraph Style / Heading Level"),
    [
      ["p", t("正文", "Normal")],
      ["h1", t("标题 1", "Heading 1")],
      ["h2", t("标题 2", "Heading 2")],
      ["h3", t("标题 3", "Heading 3")],
      ["h4", t("标题 4", "Heading 4")],
    ],
    (val) => {
      if (val === "p") {
        setBlockType(lmdocSchema.nodes.paragraph)(view.state, view.dispatch);
      } else {
        const level = Number(val.slice(1)) || 1;
        setBlockType(lmdocSchema.nodes.heading, { level })(view.state, view.dispatch);
      }
      updateToolbarState(view);
      view.focus();
    },
    "p"
  );

  fontSelectEl = makeSelect(
    t("选中文字字体（仅作用于当前选区）", "Selection Font Family"),
    [
      ["", t("字体：默认", "Font: Default")],
      [`"Times New Roman", "Songti SC", "SimSun", serif`, t("宋体", "SimSun")],
      [`"Times New Roman", "STFangsong", "FangSong", serif`, t("仿宋", "FangSong")],
      [`"Times New Roman", "Heiti SC", "SimHei", sans-serif`, t("黑体", "SimHei")],
      [`"Times New Roman", "Kaiti SC", "KaiTi", serif`, t("楷体", "KaiTi")],
      [`"PingFang SC", "Microsoft YaHei", sans-serif`, t("微软雅黑 / 苹方", "YaHei / PingFang")],
      [`"Times New Roman", Georgia, serif`, "Times New Roman"],
    ],
    (val) => {
      applyInlineMark(view, lmdocSchema.marks.font_family, val ? { family: val } : null);
      updateToolbarState(view);
      view.focus();
    }
  );

  sizeSelectEl = makeSelect(
    t("选中文字字号（仅作用于当前选区）", "Selection Font Size"),
    [
      ["", t("字号：默认", "Size: Default")],
      ["9pt", t("小五 (9pt)", "9pt")],
      ["10.5pt", t("五号 (10.5pt)", "10.5pt")],
      ["11pt", "11pt"],
      ["12pt", t("小四 (12pt)", "12pt")],
      ["14pt", t("四号 (14pt)", "14pt")],
      ["15pt", t("小三 (15pt)", "15pt")],
      ["16pt", t("三号 (16pt)", "16pt")],
      ["18pt", t("小二 (18pt)", "18pt")],
      ["22pt", t("二号 (22pt)", "22pt")],
    ],
    (val) => {
      applyInlineMark(view, lmdocSchema.marks.font_size, val ? { size: val } : null);
      updateToolbarState(view);
      view.focus();
    }
  );

  lineHeightSelectEl = makeSelect(
    t("段落行距", "Line Spacing"),
    [
      ["", t("行距：默认", "Spacing: Auto")],
      ["1.0", t("1.0 倍行距", "1.0×")],
      ["1.15", t("1.15 倍行距", "1.15×")],
      ["1.25", t("1.25 倍行距", "1.25×")],
      ["1.5", t("1.5 倍行距", "1.5×")],
      ["1.75", t("1.75 倍行距", "1.75×")],
      ["2.0", t("2.0 倍行距", "2.0×")],
    ],
    (val) => {
      actions.onTypographyChange({ lineHeight: val });
      view.focus();
    }
  );

  container.append(headingSelectEl, fontSelectEl, sizeSelectEl, lineHeightSelectEl, makeSep());

  // 4. Word-style Character Formatting + Text Color + Highlight
  const addToggleBtn = (
    label: string,
    title: string,
    run: () => void,
    check: (s: EditorState) => boolean,
    extraClass = ""
  ) => {
    const btn = makeButton(label, title, () => runAndFocus(run), "default", extraClass);
    activeChecks.push({ btn, check });
    container.appendChild(btn);
  };

  addToggleBtn(
    "B",
    t("加粗 (⌘/Ctrl+B)", "Bold (⌘/Ctrl+B)"),
    () => toggleMark(lmdocSchema.marks.bold)(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.bold),
    "lmdoc-btn-bold"
  );
  addToggleBtn(
    "I",
    t("斜体 (⌘/Ctrl+I)", "Italic (⌘/Ctrl+I)"),
    () => toggleMark(lmdocSchema.marks.italic)(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.italic),
    "lmdoc-btn-italic"
  );
  addToggleBtn(
    "U",
    t("下划线 (⌘/Ctrl+U)", "Underline (⌘/Ctrl+U)"),
    () => toggleMark(lmdocSchema.marks.underline)(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.underline),
    "lmdoc-btn-underline"
  );
  addToggleBtn(
    "S",
    t("删除线 (⌘/Ctrl+Shift+S)", "Strikethrough (⌘/Ctrl+Shift+S)"),
    () => toggleMark(lmdocSchema.marks.strike)(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.strike)
  );

  colorSelectEl = makeSelect(
    t("文字颜色（选择「A 自动」可清除颜色）", "Text Color (choose Auto to reset)"),
    [
      ["", t("A 自动", "A Auto")],
      ["#111827", t("A 黑色", "A Black")],
      ["#1D4ED8", t("A 深蓝", "A Blue")],
      ["#B91C1C", t("A 砖红", "A Red")],
      ["#047857", t("A 墨绿", "A Green")],
      ["#6B7280", t("A 深灰", "A Gray")],
      ["#7C3AED", t("A 紫色", "A Purple")],
    ],
    (val) => {
      applyTextColor(view, val);
      updateToolbarState(view);
      view.focus();
    }
  );
  container.appendChild(colorSelectEl);

  addToggleBtn(
    t("高亮", "Highlight"),
    t("文本高亮底纹 (⌘/Ctrl+Shift+H)", "Highlight Text (⌘/Ctrl+Shift+H)"),
    () => toggleMark(lmdocSchema.marks.highlight, { color: "#FEF08A" })(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.highlight)
  );
  addToggleBtn(
    "x²",
    t("上标", "Superscript"),
    () => toggleMark(lmdocSchema.marks.superscript)(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.superscript)
  );
  addToggleBtn(
    "x₂",
    t("下标", "Subscript"),
    () => toggleMark(lmdocSchema.marks.subscript)(view.state, view.dispatch),
    (s) => isMarkActive(s, lmdocSchema.marks.subscript)
  );
  container.append(
    makeButton(t("清格式", "Clear"), t("清除选中文本的行内格式", "Clear Inline Formatting"), () =>
      runAndFocus(() => clearInlineFormatting(view))
    ),
    makeSep()
  );

  // 5. Word-style Paragraph Alignment + First-Line Indent + Lists
  addToggleBtn(
    t("左齐", "Left"),
    t("左对齐", "Align Left"),
    () => setBlockAlign(view, "left"),
    (s) => getCurrentBlockAlign(s) === "left"
  );
  addToggleBtn(
    t("居中", "Center"),
    t("居中对齐", "Align Center"),
    () => setBlockAlign(view, "center"),
    (s) => getCurrentBlockAlign(s) === "center"
  );
  addToggleBtn(
    t("右齐", "Right"),
    t("右对齐", "Align Right"),
    () => setBlockAlign(view, "right"),
    (s) => getCurrentBlockAlign(s) === "right"
  );
  addToggleBtn(
    t("两端", "Justify"),
    t("两端对齐", "Justify"),
    () => setBlockAlign(view, "justify"),
    (s) => getCurrentBlockAlign(s) === "justify"
  );

  indentToggleBtn = makeButton(
    t("首行缩进", "Indent"),
    t("切换正文首行缩进 2 字符", "Toggle First-Line Indent (2ch)"),
    () => {
      currentIndentEnabled = !currentIndentEnabled;
      indentToggleBtn?.classList.toggle("is-active", currentIndentEnabled);
      actions.onTypographyChange({ firstLineIndent: currentIndentEnabled ? "2em" : "0em" });
      view.focus();
    }
  );
  indentToggleBtn.classList.toggle("is-active", currentIndentEnabled);
  container.appendChild(indentToggleBtn);

  addToggleBtn(
    t("无序", "Bullets"),
    t("项目符号列表 (⌘/Ctrl+Shift+8)", "Bullet List (⌘/Ctrl+Shift+8)"),
    () => toggleBulletList(view.state, view.dispatch),
    (s) => isInsideNode(s, "bullet_list")
  );
  addToggleBtn(
    t("有序", "Numbered"),
    t("编号列表 (⌘/Ctrl+Shift+7)", "Ordered List (⌘/Ctrl+Shift+7)"),
    () => toggleOrderedList(view.state, view.dispatch),
    (s) => isInsideNode(s, "ordered_list")
  );
  container.append(
    makeButton("⇥", t("增加列表缩进 (Tab)", "Increase Indent (Tab)"), () =>
      runAndFocus(() => indentListItem(view.state, view.dispatch))
    ),
    makeButton("⇤", t("减少列表缩进 (Shift+Tab)", "Decrease Indent (Shift+Tab)"), () =>
      runAndFocus(() => outdentListItem(view.state, view.dispatch))
    ),
    makeSep()
  );

  // 6. Formal Word Document Insertions
  container.append(
    makeButton(t("表格", "Table"), t("插入 3×3 三线表", "Insert 3×3 Table"), () =>
      runAndFocus(() => insertDefaultTable(view))
    ),
    makeButton(t("图片", "Image"), t("插入本地图片 (PNG/JPG/WebP)", "Insert Local Image (PNG/JPG/WebP)"), actions.onInsertImage),
    makeButton(t("公式", "Math"), t("插入独立 LaTeX 公式块", "Insert Display LaTeX Formula"), () =>
      runAndFocus(() => {
        const node = lmdocSchema.nodes.math_block.create({ latex: String.raw`\frac{a}{b}` });
        view.dispatch(view.state.tr.replaceSelectionWith(node));
      })
    ),
    makeButton(t("分页", "Page Break"), t("插入手动分页符 (⌘/Ctrl+Enter)", "Insert Page Break (⌘/Ctrl+Enter)"), () =>
      runAndFocus(() => insertPageBreak(view))
    ),
    makeSep(),
    makeButton(t("查找", "Find"), t("查找与替换 (⌘/Ctrl+F)", "Find & Replace (⌘/Ctrl+F)"), actions.onFindReplace)
  );

  updateToolbarState(view);
}

/**
 * Inserts or wraps Markdown syntax inside `<textarea id="md-editor">` while preserving undo stack.
 */
export function wrapMarkdownSelection(
  ta: HTMLTextAreaElement,
  prefix: string,
  suffix: string,
  placeholder: string
): void {
  const start = ta.selectionStart;
  const end = ta.selectionEnd;
  const selected = ta.value.slice(start, end) || placeholder;
  const replacement = `${prefix}${selected}${suffix}`;
  ta.focus();
  if (!document.execCommand("insertText", false, replacement)) {
    ta.setRangeText(replacement, start, end, "select");
    ta.dispatchEvent(new Event("input", { bubbles: true }));
  }
  const innerStart = start + prefix.length;
  ta.setSelectionRange(innerStart, innerStart + selected.length);
}

function prependMarkdownLine(ta: HTMLTextAreaElement, prefix: string, placeholder: string): void {
  const start = ta.selectionStart;
  const end = ta.selectionEnd;
  const value = ta.value;
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  const selected = value.slice(start, end);
  ta.focus();
  if (selected.includes("\n")) {
    const lines = value.slice(lineStart, end).split("\n");
    const updated = lines.map((l) => `${prefix}${l}`).join("\n");
    ta.setSelectionRange(lineStart, end);
    if (!document.execCommand("insertText", false, updated)) {
      ta.setRangeText(updated, lineStart, end, "end");
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    }
  } else if (start === end && value.slice(lineStart, start).trim() === "") {
    const text = `${prefix}${placeholder}`;
    if (!document.execCommand("insertText", false, text)) {
      ta.setRangeText(text, start, end, "select");
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    }
    ta.setSelectionRange(start + prefix.length, start + text.length);
  } else {
    ta.setSelectionRange(lineStart, lineStart);
    if (!document.execCommand("insertText", false, prefix)) {
      ta.setRangeText(prefix, lineStart, lineStart, "end");
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    }
  }
}

function insertMarkdownBlock(ta: HTMLTextAreaElement, snippet: string): void {
  const start = ta.selectionStart;
  const needsLeadingNewline = start > 0 && ta.value[start - 1] !== "\n";
  const text = `${needsLeadingNewline ? "\n\n" : ""}${snippet}\n`;
  ta.focus();
  if (!document.execCommand("insertText", false, text)) {
    ta.setRangeText(text, start, ta.selectionEnd, "end");
    ta.dispatchEvent(new Event("input", { bubbles: true }));
  }
}

/**
 * Mounts the Markdown-focused source toolbar shown exclusively in Markdown editing mode.
 */
export function mountMarkdownToolbar(
  container: HTMLElement,
  ta: HTMLTextAreaElement,
  actions: MarkdownToolbarActions
): void {
  container.innerHTML = "";

  container.append(
    makeButton(t("新建", "New"), t("新建空白文档 (⌘/Ctrl+N)", "New Blank Document (⌘/Ctrl+N)"), actions.onNewDocument),
    makeButton(t("打开 MD", "Open MD"), t("打开 Markdown / 文本文件 (⌘/Ctrl+O)", "Open Markdown / Text File (⌘/Ctrl+O)"), actions.onImportMarkdown),
    makeButton(t("保存 MD", "Save MD"), t("保存 Markdown 修改到原文件 (⌘/Ctrl+S)", "Save Markdown to File (⌘/Ctrl+S)"), actions.onSaveMarkdown, "accent"),
    makeButton(t("粘贴清洗", "Paste & Clean"), t("读取剪贴板并一键清洗", "Read Clipboard & Clean"), actions.onPasteClean),
    makeButton(t("导出 Word", "Export Word"), t("同步并导出原生 Word (.docx) (⌘/Ctrl+⇧+E)", "Sync & Export Native Word (.docx) (⌘/Ctrl+Shift+E)"), actions.onExportDocx, "primary"),
    makeButton(t("导出 PDF", "Export PDF"), t("独立高速导出 PDF (.pdf) (⌘/Ctrl+⇧+P)", "Export Standalone PDF (.pdf) (⌘/Ctrl+Shift+P)"), actions.onExportPdf),
    makeSep(),
    makeButton(t("撤销", "Undo"), t("撤销 (⌘/Ctrl+Z)", "Undo (⌘/Ctrl+Z)"), () => {
      ta.focus();
      document.execCommand("undo");
    }),
    makeButton(t("重做", "Redo"), t("重做 (⌘/Ctrl+Y / ⌘+⇧+Z)", "Redo (⌘/Ctrl+Y / ⌘+Shift+Z)"), () => {
      ta.focus();
      document.execCommand("redo");
    }),
    makeSep(),
    makeButton("H1", t("一级标题 (# )", "Heading 1 (# )"), () => prependMarkdownLine(ta, "# ", t("一级标题", "Heading 1"))),
    makeButton("H2", t("二级标题 (## )", "Heading 2 (## )"), () => prependMarkdownLine(ta, "## ", t("二级标题", "Heading 2"))),
    makeButton("H3", t("三级标题 (### )", "Heading 3 (### )"), () => prependMarkdownLine(ta, "### ", t("三级标题", "Heading 3"))),
    makeButton("H4", t("四级标题 (#### )", "Heading 4 (#### )"), () => prependMarkdownLine(ta, "#### ", t("四级标题", "Heading 4"))),
    makeSep(),
    makeButton(t("粗体", "Bold"), t("Markdown 加粗 (**...**)", "Bold (**...**)"), () => wrapMarkdownSelection(ta, "**", "**", t("加粗文本", "bold text"))),
    makeButton(t("斜体", "Italic"), t("Markdown 斜体 (*...*)", "Italic (*...*)"), () => wrapMarkdownSelection(ta, "*", "*", t("斜体文本", "italic text"))),
    makeButton(t("删除线", "Strike"), t("Markdown 删除线 (~~...~~)", "Strikethrough (~~...~~)"), () => wrapMarkdownSelection(ta, "~~", "~~", t("删除文本", "strikethrough"))),
    makeButton(t("高亮", "Mark"), t("Markdown 高亮 (==...==)", "Highlight (==...==)"), () => wrapMarkdownSelection(ta, "==", "==", t("高亮内容", "highlighted"))),
    makeButton(t("行内代码", "Code"), t("行内代码 (`...`)", "Inline Code (`...`)"), () => wrapMarkdownSelection(ta, "`", "`", "code")),
    makeButton(t("链接", "Link"), t("插入超链接 ([文本](url))", "Insert Link ([text](url))"), () => wrapMarkdownSelection(ta, "[", "](https://)", t("链接文字", "link text"))),
    makeButton(t("网图", "Image URL"), t("插入网络图片链接 (![说明](URL))", "Insert Remote Image URL (![alt](URL))"), actions.onInsertRemoteImage),
    makeSep(),
    makeButton(t("无序", "Bullets"), t("无序列表 (- )", "Bullet List (- )"), () => prependMarkdownLine(ta, "- ", t("列表项", "List item"))),
    makeButton(t("有序", "Numbered"), t("有序列表 (1. )", "Ordered List (1. )"), () => prependMarkdownLine(ta, "1. ", t("列表项", "List item"))),
    makeButton(t("任务", "Task"), t("任务列表 (- [ ] )", "Task List (- [ ] )"), () => prependMarkdownLine(ta, "- [ ] ", t("待办事项", "Todo item"))),
    makeButton(t("引用", "Quote"), t("块引用 (> )", "Blockquote (> )"), () => prependMarkdownLine(ta, "> ", t("引用内容", "Quote"))),
    makeButton(t("提示块", "Callout"), t("插入 GitHub Callout 提示块", "Insert GitHub Callout"), () =>
      insertMarkdownBlock(ta, t("> [!NOTE]\n> 在此输入提示内容", "> [!NOTE]\n> Enter callout text here"))
    ),
    makeButton(t("代码块", "Code Block"), t("插入围栏代码块 (```)", "Insert Fenced Code Block (```)"), () =>
      insertMarkdownBlock(ta, t("```python\n# 在此输入代码\n```", "```python\n# Enter code here\n```"))
    ),
    makeSep(),
    makeButton(t("$公式$", "$Math$"), t("插入行内 LaTeX 公式", "Insert Inline LaTeX Formula"), () => wrapMarkdownSelection(ta, "$", "$", "E = mc^2")),
    makeButton(t("$$块公式$$", "$$Block$$"), t("插入块级 LaTeX 公式", "Insert Display LaTeX Formula"), () =>
      insertMarkdownBlock(ta, "$$\n\\int_a^b f(x)\\,dx\n$$")
    ),
    makeButton(t("表格", "Table"), t("插入 Markdown 表格", "Insert Markdown Table"), () =>
      insertMarkdownBlock(
        ta,
        t(
          "| 列 1 | 列 2 | 列 3 |\n| :--- | :---: | ---: |\n| 内容 | 内容 | 内容 |",
          "| Col 1 | Col 2 | Col 3 |\n| :--- | :---: | ---: |\n| Cell | Cell | Cell |"
        )
      )
    ),
    makeButton("Mermaid", t("插入 Mermaid 流程图", "Insert Mermaid Diagram"), () =>
      insertMarkdownBlock(
        ta,
        t(
          "```mermaid\ngraph LR\n  A[输入] --> B[处理]\n  B --> C[输出]\n```",
          "```mermaid\ngraph LR\n  A[Input] --> B[Process]\n  B --> C[Output]\n```"
        )
      )
    ),
    makeButton(t("分割线", "Divider"), t("插入水平分割线 (---)", "Insert Horizontal Rule (---)"), () => insertMarkdownBlock(ta, "---")),
    makeSep(),
    makeButton(t("查找", "Find"), t("查找与替换 (⌘/Ctrl+F)", "Find & Replace (⌘/Ctrl+F)"), actions.onFindReplace)
  );
}
