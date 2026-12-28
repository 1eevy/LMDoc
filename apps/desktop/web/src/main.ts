import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "katex/dist/katex.min.css";
import { baseKeymap, chainCommands, setBlockType, toggleMark } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import type { Node as PMNode } from "prosemirror-model";
import { EditorState } from "prosemirror-state";
import { goToNextCell } from "prosemirror-tables";
import "prosemirror-tables/style/tables.css";
import { EditorView } from "prosemirror-view";
import "prosemirror-view/style/prosemirror.css";
import {
  DEMO_AST,
  astToProseMirrorDoc,
  proseMirrorDocToAst,
  type LmDocAst,
  type LmDocMeta,
} from "./astBridge";
import { astToMarkdown, buildStandaloneHtml } from "./exporters";
import {
  getLocale,
  localizeThemeName,
  onLocaleChange,
  setLocale,
  t,
  toggleLocale,
} from "./i18n";
import { FigureNodeView, rasterizeSvgToPngDataUrl } from "./nodeViews/figureNodeView";
import { MathNodeView } from "./nodeViews/mathNodeView";
import { createA4PaginationPlugin, refreshPagination } from "./pagination/a4Pagination";
import {
  createHeadingNumberingPlugin,
  extractHeadingFormats,
  refreshHeadingNumbering,
} from "./plugins/headingNumbering";
import {
  indentListItem,
  outdentListItem,
  splitListItem,
  toggleBulletList,
  toggleCodeBlock,
  toggleLink,
  toggleOrderedList,
  wrapBlockquote,
  wrapCallout,
} from "./plugins/listCommands";
import { createTablePlugins } from "./plugins/tableControls";
import { lmdocSchema } from "./schema";
import { mountFindReplace, type FindReplaceController } from "./ui/findReplace";
import { openInputModal } from "./ui/inputModal";
import {
  mountMenubar,
  type ColorScheme,
  type EditorMode,
  type MenubarController,
  type ZoomSetting,
} from "./ui/menubar";
import {
  openThemeManagerModal,
  type ThemeListItem,
  type ThemeSpec,
} from "./ui/themeManager";
import {
  clearInlineFormatting,
  insertDefaultMermaid,
  insertDefaultTable,
  insertPageBreak,
  mountMarkdownToolbar,
  mountWordToolbar,
  syncWordTypographyControls,
  updateToolbarState,
  updateToolbarTheme,
  updateToolbarThemes,
  wrapMarkdownSelection,
  type WordTypographyOverrides,
} from "./ui/toolbar";
import { resolveCachedImagesInHtml, storeImageFileInCache } from "./utils/imageCache";

interface CleanOptions {
  strip_web_citations: boolean;
  strip_ai_pleasantries: boolean;
  normalize_emoji_bullets: boolean;
  strip_heading_numbers: boolean;
  absorb_captions: boolean;
  strip_thinking_blocks: boolean;
  convert_mermaid_blocks: boolean;
  clean_inline_code: boolean;
}

interface CleanStats {
  used_html_track: boolean;
  extracted_katex_nodes: number;
  stripped_citations: number;
  stripped_pleasantry_lines: number;
  normalized_math_delimiters: number;
  repaired_cjk_bolds: number;
  stripped_heading_numbers: number;
  absorbed_captions: number;
  converted_mermaid_blocks: number;
  cleaned_inline_codes?: number;
}

interface CleanPasteResponse {
  document: LmDocAst;
  normalized_markdown: string;
  stats: CleanStats;
}

interface ThemeBundle {
  spec: ThemeSpec;
  css: string;
}

interface ExportResponse {
  cancelled: boolean;
  docx_path?: string | null;
}

interface SaveTextResponse {
  cancelled: boolean;
  path?: string | null;
}

interface OpenTextResponse {
  cancelled: boolean;
  path?: string | null;
  filename?: string | null;
  content?: string | null;
  document?: LmDocAst | null;
}

const cleanOptions: CleanOptions = {
  strip_web_citations: true,
  strip_ai_pleasantries: true,
  normalize_emoji_bullets: true,
  strip_heading_numbers: true,
  absorb_captions: true,
  strip_thinking_blocks: true,
  convert_mermaid_blocks: true,
  clean_inline_code: true,
};

const MM_TO_PX = 96 / 25.4;

const DEFAULT_THEME_BUNDLE: ThemeBundle = {
  spec: {
    id: "academic",
    name: "学术论文",
    description: "",
    paper: { name: "A4", width_mm: 210, height_mm: 297, margin_top_mm: 25.4, margin_bottom_mm: 25.4, margin_left_mm: 31.7, margin_right_mm: 31.7 },
    fonts: { body_latin: "Times New Roman", body_cjk: "SimSun", heading_latin: "Times New Roman", heading_cjk: "SimHei", mono_latin: "Consolas", mono_cjk: "SimSun", math_font: "Cambria Math" },
    body: { font_size_pt: 10.5, line_height_multiple: 1.5, first_line_indent_chars: 2, space_after_pt: 4, text_color_hex: "1A1A1A", justify: true },
    headings: [
      { level: 1, font_size_pt: 15, bold: true, space_before_pt: 14, space_after_pt: 8, color_hex: "111111", numbering_format: "decimal" },
      { level: 2, font_size_pt: 14, bold: true, space_before_pt: 12, space_after_pt: 6, color_hex: "111111", numbering_format: "decimal" },
      { level: 3, font_size_pt: 12, bold: true, space_before_pt: 10, space_after_pt: 4, color_hex: "111111", numbering_format: "decimal" },
      { level: 4, font_size_pt: 10.5, bold: true, space_before_pt: 8, space_after_pt: 4, color_hex: "111111", numbering_format: "decimal" },
    ],
    table: { three_line_table: true, header_fill_hex: null, border_color_hex: "000000", outer_border_pt: 1.5, inner_border_pt: 0.75, font_size_pt: 9.5, repeat_header: true, prevent_row_split: true },
    code: { font_size_pt: 9, background_hex: "F6F8FA", border_hex: "D0D7DE", inline_code_box: false },
    header_footer: { show_header: true, header_text: "", show_page_numbers: true },
  },
  css: `/* LMDoc ThemeSpec: academic */
:root {
  --lmdoc-paper-width: 210mm;
  --lmdoc-paper-height: 297mm;
  --lmdoc-margin-top: 25.4mm;
  --lmdoc-margin-bottom: 25.4mm;
  --lmdoc-margin-left: 31.7mm;
  --lmdoc-margin-right: 31.7mm;
  --lmdoc-font-body: "Times New Roman", "SimSun", serif;
  --lmdoc-font-heading: "Times New Roman", "SimHei", sans-serif;
  --lmdoc-font-mono: "Consolas", "SimSun", monospace;
  --lmdoc-body-size: 10.5pt;
  --lmdoc-body-line-height: 1.5;
  --lmdoc-body-indent: 2em;
  --lmdoc-body-space-after: 4pt;
  --lmdoc-body-color: #1A1A1A;
  --lmdoc-body-align: justify;
  --lmdoc-h1-size: 15pt;
  --lmdoc-h1-weight: 700;
  --lmdoc-h1-color: #111111;
  --lmdoc-h1-space-before: 14pt;
  --lmdoc-h1-space-after: 8pt;
  --lmdoc-h2-size: 14pt;
  --lmdoc-h2-weight: 700;
  --lmdoc-h2-color: #111111;
  --lmdoc-h2-space-before: 12pt;
  --lmdoc-h2-space-after: 6pt;
  --lmdoc-h3-size: 12pt;
  --lmdoc-h3-weight: 700;
  --lmdoc-h3-color: #111111;
  --lmdoc-h3-space-before: 10pt;
  --lmdoc-h3-space-after: 4pt;
  --lmdoc-h4-size: 10.5pt;
  --lmdoc-h4-weight: 700;
  --lmdoc-h4-color: #111111;
  --lmdoc-h4-space-before: 8pt;
  --lmdoc-h4-space-after: 4pt;
  --lmdoc-table-border-color: #000000;
  --lmdoc-table-header-bg: transparent;
  --lmdoc-table-font-size: 9.5pt;
  --lmdoc-code-size: 9pt;
  --lmdoc-code-bg: #F6F8FA;
  --lmdoc-code-border: #D0D7DE;
}`,
};

let availableThemes: ThemeListItem[] = [];
let currentThemeId = "academic";
let currentThemeBundle: ThemeBundle = DEFAULT_THEME_BUNDLE;
let currentMeta: LmDocMeta = { title: "", theme_id: "academic" };
let currentDocName = "";
let isDirty = false;
let lastRawPaste = "";
let lastRawHtml: string | null = null;
let replaceFullOnPaste = true;
let totalPages = 1;
let currentZoom: ZoomSetting = 100;
let currentFitScale = 1;
let currentColorScheme: ColorScheme = "light";
let currentMarkdownPath: string | null = null;
let currentMarkdownSource: string | null = null;
let showOutline = false;
let showPageBreaks = true;
let currentMode: EditorMode = "wysiwyg";
let modeSwitchInFlight = false;
let cleanEpoch = 0;
let menubarCtrl: MenubarController | null = null;
let findReplaceCtrl: FindReplaceController | null = null;
let toastTimer: number | null = null;
let autosaveTimer: number | null = null;
let derivedUiTimer: number | null = null;
let mdStatusTimer: number | null = null;
const AUTOSAVE_KEY = "lmdoc_autosave_draft_v1";
const AUTOSAVE_MD_KEY = "lmdoc_autosave_md_v1";
const COLOR_SCHEME_KEY = "lmdoc_color_scheme_v1";

function showToast(message: string, durationMs = 7000): void {
  const el = document.getElementById("lmdoc-status-msg");
  if (!el) return;
  const isError = /失败|错误|无效|无法|failed|error|invalid/i.test(message);
  const effectiveMs = isError ? Math.max(durationMs, 10000) : Math.max(durationMs, 6500);
  el.textContent = message;
  el.title = message;
  el.classList.toggle("is-error", isError);
  el.classList.add("is-visible");
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    el.classList.remove("is-visible");
    toastTimer = null;
  }, effectiveMs);
}

function sanitizeBaseName(raw: string): string {
  const cleaned = raw.replace(/[\\/:*?"<>|]+/g, "_").trim();
  return cleaned || t("LMDoc_文档", "LMDoc_Document");
}

function basenameOf(filePath?: string | null): string {
  if (!filePath) return "";
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

function deriveDocTitle(view: EditorView): string {
  let headingText = "";
  view.state.doc.forEach((node) => {
    if (!headingText && node.type.name === "heading") {
      headingText = node.textContent.trim();
    }
  });
  return headingText || currentDocName || t("未命名文档", "Untitled");
}

function syncDocTitle(view: EditorView): void {
  const title = deriveDocTitle(view);
  currentMeta.title = title;
  menubarCtrl?.setDocTitle(title, isDirty);
}

function updateStatusBar(view: EditorView): void {
  const statusEl = document.getElementById("lmdoc-status");
  if (!statusEl) return;
  if (currentMode === "markdown") {
    const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
    const raw = mdEl?.value ?? "";
    const charCount = raw.replace(/\s+/g, "").length;
    const lineCount = raw ? raw.split("\n").length : 1;
    const parts = [t(`${charCount} 字`, `${charCount} chars`), t(`${lineCount} 行`, `${lineCount} lines`)];
    if (currentMarkdownPath && isDirty) parts.push(t("未保存", "Unsaved"));
    statusEl.textContent = parts.join(" · ");
  } else {
    const charCount = view.state.doc.textContent.replace(/\s+/g, "").length;
    let mathCount = 0;
    let tableCount = 0;
    view.state.doc.descendants((node) => {
      if (node.type.name === "math_inline" || node.type.name === "math_block") mathCount++;
      if (node.type.name === "table") tableCount++;
    });
    const parts = [t(`${charCount} 字`, `${charCount} chars`), t(`${totalPages} 页`, `${totalPages} pg`)];
    if (mathCount > 0) parts.push(t(`${mathCount} 公式`, `${mathCount} math`));
    if (tableCount > 0) parts.push(t(`${tableCount} 表格`, `${tableCount} tables`));
    statusEl.textContent = parts.join(" · ");
  }
}

function scheduleDerivedUiUpdate(view: EditorView): void {
  if (derivedUiTimer !== null) window.clearTimeout(derivedUiTimer);
  derivedUiTimer = window.setTimeout(() => {
    derivedUiTimer = null;
    if (showOutline) updateOutline(view);
    syncDocTitle(view);
    updateStatusBar(view);
  }, 120);
}

function updateOutline(view: EditorView): void {
  const listEl = document.getElementById("lmdoc-outline");
  if (!listEl) return;
  listEl.innerHTML = "";

  let count = 0;
  view.state.doc.forEach((node, offset) => {
    if (node.type.name !== "heading") return;
    count++;
    const level = Number(node.attrs.level ?? 1);
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `lmdoc-outline-item lmdoc-outline-h${Math.min(4, level)}`;
    btn.style.paddingLeft = `${(level - 1) * 12 + 6}px`;
    const badge = document.createElement("span");
    badge.className = "lmdoc-outline-badge";
    badge.textContent = `H${level}`;
    const textSpan = document.createElement("span");
    textSpan.className = "lmdoc-outline-text";
    textSpan.textContent = node.textContent.trim() || t(`无标题 H${level}`, `Untitled H${level}`);
    btn.append(badge, textSpan);
    btn.onclick = () => {
      const dom = view.nodeDOM(offset);
      if (dom instanceof HTMLElement) {
        dom.scrollIntoView({ behavior: "smooth", block: "center" });
      }
    };
    listEl.appendChild(btn);
  });

  if (count === 0) {
    const empty = document.createElement("div");
    empty.className = "lmdoc-outline-empty";
    empty.textContent = t("当前文档暂无标题章节", "No headings in this document");
    listEl.appendChild(empty);
  }
}

function formatCleanStatsSummary(stats: CleanStats | null): string | null {
  if (!stats) return null;
  const parts: string[] = [];
  if (stats.extracted_katex_nodes > 0) parts.push(t(`公式 ${stats.extracted_katex_nodes}`, `${stats.extracted_katex_nodes} math`));
  if (stats.stripped_citations > 0) parts.push(t(`去角标 ${stats.stripped_citations}`, `-${stats.stripped_citations} citations`));
  if (stats.stripped_pleasantry_lines > 0) parts.push(t(`去客套 ${stats.stripped_pleasantry_lines}`, `-${stats.stripped_pleasantry_lines} filler`));
  if (stats.normalized_math_delimiters > 0) parts.push(t(`规范公式 ${stats.normalized_math_delimiters}`, `${stats.normalized_math_delimiters} math fixed`));
  if (stats.absorbed_captions > 0) parts.push(t(`题注 ${stats.absorbed_captions}`, `${stats.absorbed_captions} captions`));
  if ((stats.cleaned_inline_codes ?? 0) > 0) parts.push(t(`伪代码 ${stats.cleaned_inline_codes}`, `${stats.cleaned_inline_codes} code`));
  if (stats.converted_mermaid_blocks > 0) parts.push(`Mermaid ${stats.converted_mermaid_blocks}`);
  if (parts.length === 0) return t("已清洗", "Cleaned");
  return t(`已清洗：${parts.join(" · ")}`, `Cleaned: ${parts.join(" · ")}`);
}

function applyColorScheme(scheme: ColorScheme): void {
  currentColorScheme = scheme;
  document.documentElement.dataset.colorScheme = scheme;
  menubarCtrl?.setColorScheme(scheme);
  try {
    window.localStorage.setItem(COLOR_SCHEME_KEY, scheme);
  } catch {
    // Ignore storage errors
  }
}

function initColorScheme(): void {
  let initial: ColorScheme = "light";
  try {
    const saved = window.localStorage.getItem(COLOR_SCHEME_KEY);
    if (saved === "dark" || saved === "light") {
      initial = saved;
    } else if (window.matchMedia?.("(prefers-color-scheme: dark)").matches) {
      initial = "dark";
    }
  } catch {
    // Ignore storage errors
  }
  applyColorScheme(initial);
}

function computeFitZoomFactor(): number {
  const canvas = document.getElementById("canvas");
  const editorEl = document.getElementById("editor");
  const paperWidthMm = currentThemeBundle.spec.paper.width_mm ?? 210;
  const basePaperWidthPx =
    editorEl && editorEl.offsetWidth > 0 ? editorEl.offsetWidth : paperWidthMm * MM_TO_PX;
  if (!canvas || basePaperWidthPx <= 0) return 1;
  const style = window.getComputedStyle(canvas);
  const padL = parseFloat(style.paddingLeft) || 0;
  const padR = parseFloat(style.paddingRight) || 0;
  const availableWidth = Math.max(320, canvas.clientWidth - padL - padR - 4);
  return Math.max(0.5, Math.min(3.0, availableWidth / basePaperWidthPx));
}

function applyZoom(setting: ZoomSetting, view: EditorView): void {
  currentZoom = setting === "fit" ? "fit" : Math.max(50, Math.min(250, setting));
  const stage = document.getElementById("editor-zoom-stage");
  const mdWrap = document.getElementById("md-editor-wrap");
  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;

  if (currentZoom === "fit") {
    currentFitScale = computeFitZoomFactor();
    if (stage) (stage.style as unknown as { zoom: string }).zoom = currentFitScale.toFixed(4);
    mdWrap?.classList.add("is-full-width");
    if (mdWrap) mdWrap.style.maxWidth = "";
    if (mdEl) mdEl.style.fontSize = "13.5px";
  } else {
    const factor = currentZoom / 100;
    currentFitScale = factor;
    if (stage) (stage.style as unknown as { zoom: string }).zoom = `${factor}`;
    mdWrap?.classList.remove("is-full-width");
    if (mdWrap) mdWrap.style.maxWidth = `min(100%, ${Math.round(900 * factor)}px)`;
    if (mdEl) mdEl.style.fontSize = `${(13.5 * factor).toFixed(1)}px`;
  }

  menubarCtrl?.setZoomLabel(currentZoom);
  updateStatusBar(view);
}

function syncOutlineSidebar(view?: EditorView): void {
  const ws = document.getElementById("workspace");
  if (!ws) return;
  ws.classList.toggle("hide-outline", !showOutline);
  menubarCtrl?.setOutlineOpen(showOutline);
  if (showOutline && view) {
    updateOutline(view);
  }
}

function togglePageBreaksVisibility(): void {
  showPageBreaks = !showPageBreaks;
  const editorEl = document.getElementById("editor");
  if (editorEl) {
    editorEl.dataset.showPageBreaks = showPageBreaks ? "true" : "false";
  }
}

function scheduleAutosave(view: EditorView): void {
  if (autosaveTimer !== null) window.clearTimeout(autosaveTimer);
  autosaveTimer = window.setTimeout(() => {
    try {
      const ast = proseMirrorDocToAst(view.state.doc, {
        ...currentMeta,
        title: deriveDocTitle(view),
        theme_id: currentThemeId,
      });
      window.localStorage.setItem(AUTOSAVE_KEY, JSON.stringify(ast));
      window.localStorage.removeItem(AUTOSAVE_MD_KEY);
    } catch {
      // Ignore storage quota / private mode errors
    }
  }, 600);
}

function scheduleMarkdownAutosave(mdText: string): void {
  if (autosaveTimer !== null) window.clearTimeout(autosaveTimer);
  autosaveTimer = window.setTimeout(() => {
    try {
      const firstHeading = mdText.match(/^#{1,4}\s+(.+)$/m)?.[1]?.trim();
      const title = firstHeading || currentDocName || t("未命名文档", "Untitled Document");
      window.localStorage.setItem(
        AUTOSAVE_MD_KEY,
        JSON.stringify({ title, theme_id: currentThemeId, markdown: mdText })
      );
      window.localStorage.removeItem(AUTOSAVE_KEY);
    } catch {
      // Ignore storage quota / private mode errors
    }
  }, 600);
}

function insertTextIntoMarkdownEditor(mdEl: HTMLTextAreaElement, text: string): void {
  const start = mdEl.selectionStart;
  const end = mdEl.selectionEnd;
  mdEl.focus();
  mdEl.setSelectionRange(start, end);
  if (!document.execCommand("insertText", false, text)) {
    mdEl.setRangeText(text, start, end, "end");
    mdEl.dispatchEvent(new Event("input", { bubbles: true }));
  }
}

function prefixMarkdownLine(mdEl: HTMLTextAreaElement, prefix: string): void {
  const start = mdEl.selectionStart;
  const val = mdEl.value;
  const lineStart = val.lastIndexOf("\n", start - 1) + 1;
  const lineEndIdx = val.indexOf("\n", start);
  const lineEnd = lineEndIdx === -1 ? val.length : lineEndIdx;
  const line = val.slice(lineStart, lineEnd);
  const stripped = line.replace(/^#{1,6}\s+/, "");
  const nextLine = prefix ? `${prefix}${stripped}` : stripped;
  mdEl.focus();
  mdEl.setSelectionRange(lineStart, lineEnd);
  if (!document.execCommand("insertText", false, nextLine)) {
    mdEl.setRangeText(nextLine, lineStart, lineEnd, "end");
    mdEl.dispatchEvent(new Event("input", { bubbles: true }));
  }
}

async function syncMarkdownIntoEditor(view: EditorView): Promise<void> {
  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  if (!mdEl) return;
  const rawMd = mdEl.value;
  const preserveOptions: CleanOptions = {
    strip_web_citations: false,
    strip_ai_pleasantries: false,
    normalize_emoji_bullets: false,
    strip_heading_numbers: false,
    absorb_captions: true,
    strip_thinking_blocks: false,
    convert_mermaid_blocks: true,
    clean_inline_code: cleanOptions.clean_inline_code,
  };
  const resp = await invoke<CleanPasteResponse>("clean_paste", {
    plain: rawMd,
    html: null,
    options: preserveOptions,
  });
  const pmDoc = astToProseMirrorDoc(resp.document);
  resetEditorDocument(view, pmDoc);
}

function resetEditorDocument(view: EditorView, pmDoc: PMNode): void {
  const freshState = EditorState.create({
    doc: pmDoc,
    plugins: view.state.plugins,
  });
  view.updateState(freshState);
  const printableMm = Math.max(
    60,
    currentThemeBundle.spec.paper.height_mm -
      currentThemeBundle.spec.paper.margin_top_mm -
      currentThemeBundle.spec.paper.margin_bottom_mm
  );
  // EditorState.create() already initializes heading numbering decorations via liveFormats;
  // dispatch only pagination refresh here to avoid a redundant full-view transaction.
  refreshPagination(view, {
    pageContentHeightPx: Math.round(printableMm * MM_TO_PX),
    headerText: currentThemeBundle.spec.header_footer.show_header
      ? currentThemeBundle.spec.header_footer.header_text
      : "",
  });
  updateToolbarState(view);
  if (showOutline) updateOutline(view);
  syncDocTitle(view);
  updateStatusBar(view);
}

const typographyOverrides: WordTypographyOverrides = {
  lineHeight: "",
  firstLineIndent: "",
};

function applyTypographyOverrides(patch: Partial<WordTypographyOverrides>, view: EditorView): void {
  Object.assign(typographyOverrides, patch);
  let overrideEl = document.getElementById("lmdoc-typography-overrides");
  if (!overrideEl) {
    overrideEl = document.createElement("style");
    overrideEl.id = "lmdoc-typography-overrides";
    document.head.appendChild(overrideEl);
  }
  const decls: string[] = [];
  if (typographyOverrides.lineHeight) {
    decls.push(`--lmdoc-body-line-height: ${typographyOverrides.lineHeight};`);
  }
  if (typographyOverrides.firstLineIndent) {
    decls.push(`--lmdoc-body-indent: ${typographyOverrides.firstLineIndent};`);
  }
  overrideEl.textContent = decls.length > 0 ? `:root { ${decls.join(" ")} }` : "";

  const printableMm = Math.max(
    60,
    currentThemeBundle.spec.paper.height_mm -
      currentThemeBundle.spec.paper.margin_top_mm -
      currentThemeBundle.spec.paper.margin_bottom_mm
  );
  refreshPagination(view, {
    pageContentHeightPx: Math.round(printableMm * MM_TO_PX),
    headerText: currentThemeBundle.spec.header_footer.show_header
      ? currentThemeBundle.spec.header_footer.header_text
      : "",
  });
}

function getScrollRatio(el: HTMLElement | null): number {
  if (!el) return 0;
  const maxScroll = el.scrollHeight - el.clientHeight;
  if (maxScroll <= 0) return 0;
  return Math.max(0, Math.min(1, el.scrollTop / maxScroll));
}

function setScrollRatio(el: HTMLElement | null, ratio: number): void {
  if (!el) return;
  const clamped = Math.max(0, Math.min(1, ratio));
  const maxScroll = el.scrollHeight - el.clientHeight;
  el.scrollTop = maxScroll > 0 ? Math.round(clamped * maxScroll) : 0;
}

async function switchEditorMode(mode: EditorMode, view: EditorView): Promise<void> {
  if (mode === currentMode || modeSwitchInFlight) return;
  modeSwitchInFlight = true;
  try {
    const canvas = document.getElementById("canvas");
    const stage = document.getElementById("editor-zoom-stage");
    const mdWrap = document.getElementById("md-editor-wrap");
    const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
    const wordToolbar = document.getElementById("toolbar");
    const mdToolbar = document.getElementById("md-toolbar");
    const floatBar = document.querySelector<HTMLElement>(".lmdoc-table-floating-bar");

    if (mode === "markdown") {
      const savedRatio = getScrollRatio(canvas);
      if (mdEl) {
        if (currentMarkdownPath && currentMarkdownSource !== null) {
          mdEl.value = currentMarkdownSource;
        } else {
          const ast = proseMirrorDocToAst(view.state.doc, currentMeta);
          mdEl.value = astToMarkdown(ast);
        }
      }
      if (stage) stage.style.display = "none";
      if (mdWrap) mdWrap.style.display = "flex";
      if (wordToolbar) wordToolbar.style.display = "none";
      if (mdToolbar) mdToolbar.style.display = "flex";
      if (floatBar) floatBar.style.display = "none";
      currentMode = "markdown";
      menubarCtrl?.setMode("markdown");
      applyZoom(currentZoom, view);
      if (canvas) canvas.scrollTop = 0;
      mdEl?.focus({ preventScroll: true });
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          setScrollRatio(mdEl, savedRatio);
        });
      });
    } else {
      const savedRatio = getScrollRatio(mdEl);
      if (currentMarkdownPath && mdEl) {
        currentMarkdownSource = mdEl.value;
      }
      await syncMarkdownIntoEditor(view);
      if (mdWrap) mdWrap.style.display = "none";
      if (stage) stage.style.display = "block";
      if (mdToolbar) mdToolbar.style.display = "none";
      if (wordToolbar) wordToolbar.style.display = "flex";
      currentMode = "wysiwyg";
      menubarCtrl?.setMode("wysiwyg");
      applyZoom(currentZoom, view);
      await applyTheme(currentThemeId, view);
      if (view.dom instanceof HTMLElement) {
        view.dom.focus({ preventScroll: true });
      }
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          setScrollRatio(canvas, savedRatio);
        });
      });
      window.setTimeout(() => {
        if (currentMode === "wysiwyg") setScrollRatio(canvas, savedRatio);
      }, 120);
    }
  } catch (err) {
    showToast(t(`切换模式失败：${String(err)}`, `Mode switch failed: ${String(err)}`), 4500);
  } finally {
    modeSwitchInFlight = false;
  }
}

async function refreshThemeCatalog(): Promise<ThemeListItem[]> {
  try {
    availableThemes = await invoke<ThemeListItem[]>("list_themes");
    updateToolbarThemes(
      availableThemes.map((item) => ({ id: item.spec.id, name: item.spec.name })),
      currentThemeId
    );
  } catch (err) {
    console.warn("list_themes failed:", err);
  }
  return availableThemes;
}

async function openThemeManager(view: EditorView): Promise<void> {
  const list = await refreshThemeCatalog();
  if (list.length === 0) {
    showToast(t("无法加载主题列表", "Failed to load theme list"), 3500);
    return;
  }
  openThemeManagerModal({
    themes: list,
    activeThemeId: currentThemeId,
    onSave: async (spec: ThemeSpec) => {
      const bundle = await invoke<ThemeBundle>("save_theme", { spec });
      const updatedList = await refreshThemeCatalog();
      applyThemeBundle(bundle, view);
      const displayName = localizeThemeName(bundle.spec.id, bundle.spec.name);
      showToast(t(`已保存并应用主题：${displayName}`, `Saved & applied theme: ${displayName}`));
      return updatedList;
    },
    onDeleteOrReset: async (themeId: string) => {
      const wasBuiltin = availableThemes.some((item) => item.spec.id === themeId && item.is_builtin);
      const updatedList = await invoke<ThemeListItem[]>("delete_or_reset_theme", { themeId });
      availableThemes = updatedList;
      const nextActiveId = updatedList.some((item) => item.spec.id === currentThemeId)
        ? currentThemeId
        : updatedList[0]?.spec.id ?? "academic";
      updateToolbarThemes(
        availableThemes.map((item) => ({ id: item.spec.id, name: item.spec.name })),
        nextActiveId
      );
      await applyTheme(nextActiveId, view);
      showToast(
        wasBuiltin
          ? t("已恢复内置主题默认设置", "Restored built-in theme defaults")
          : t("已删除自定义主题", "Deleted custom theme")
      );
      return { themes: updatedList, nextActiveId };
    },
  });
}

function applyThemeBundle(bundle: ThemeBundle, view: EditorView): void {
  const presetId = bundle.spec.id;
  currentThemeId = presetId;
  currentMeta.theme_id = presetId;
  currentThemeBundle = bundle;
  updateToolbarTheme(presetId);
  typographyOverrides.lineHeight = "";
  typographyOverrides.firstLineIndent = "";
  const overrideEl = document.getElementById("lmdoc-typography-overrides");
  if (overrideEl) overrideEl.textContent = "";
  syncWordTypographyControls((bundle.spec.body.first_line_indent_chars ?? 0) > 0);

  let styleEl = document.getElementById("lmdoc-theme-vars");
  if (!styleEl) {
    styleEl = document.createElement("style");
    styleEl.id = "lmdoc-theme-vars";
    document.head.appendChild(styleEl);
  }
  styleEl.textContent = bundle.css;

  const editorEl = document.getElementById("editor");
  if (editorEl) {
    editorEl.dataset.theme = presetId;
    editorEl.dataset.threeLine = bundle.spec.table.three_line_table ? "true" : "false";
    editorEl.dataset.numbering = bundle.spec.headings[0]?.numbering_format ?? "none";
    editorEl.dataset.inlineCodeBox = bundle.spec.code.inline_code_box ? "true" : "false";
  }
  refreshHeadingNumbering(view, extractHeadingFormats(bundle.spec));

  const printableMm = Math.max(
    60,
    bundle.spec.paper.height_mm -
      bundle.spec.paper.margin_top_mm -
      bundle.spec.paper.margin_bottom_mm
  );
  refreshPagination(view, {
    pageContentHeightPx: Math.round(printableMm * MM_TO_PX),
    headerText: bundle.spec.header_footer.show_header
      ? bundle.spec.header_footer.header_text
      : "",
  });

  updateStatusBar(view);
}

async function applyTheme(presetId: string, view: EditorView): Promise<void> {
  let bundle: ThemeBundle;
  try {
    bundle = await invoke<ThemeBundle>("get_theme_bundle", { presetId });
  } catch (err) {
    if (presetId !== "academic") {
      try {
        bundle = await invoke<ThemeBundle>("get_theme_bundle", { presetId: "academic" });
      } catch {
        showToast(t(`切换主题失败：${String(err)}`, `Failed to switch theme: ${String(err)}`), 4000);
        return;
      }
    } else {
      showToast(t(`切换主题失败：${String(err)}`, `Failed to switch theme: ${String(err)}`), 4000);
      return;
    }
  }
  applyThemeBundle(bundle, view);
}

async function runCleanAndApply(
  view: EditorView,
  plain: string,
  html: string | null,
  replaceWhole: boolean,
  sourceName?: string,
  silentToast = false
): Promise<void> {
  const epoch = ++cleanEpoch;
  let resp: CleanPasteResponse;
  try {
    resp = await invoke<CleanPasteResponse>("clean_paste", {
      plain,
      html,
      options: cleanOptions,
    });
  } catch (err) {
    showToast(t(`清洗失败：${String(err)}`, `Clean failed: ${String(err)}`), 4500);
    return;
  }
  if (epoch !== cleanEpoch) return;
  const ast = resp.document;
  const stats = resp.stats;

  if (sourceName) currentDocName = sourceName;
  currentMeta = { ...currentMeta, ...(ast.meta ?? {}), theme_id: currentThemeId };

  if (currentMode === "markdown" && !replaceWhole) {
    const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
    if (mdEl) {
      const cleanedMd = astToMarkdown(ast);
      insertTextIntoMarkdownEditor(mdEl, cleanedMd);
      isDirty = true;
      if (currentMarkdownPath) currentMarkdownSource = mdEl.value;
      scheduleMarkdownAutosave(mdEl.value);
      updateStatusBar(view);
      if (!silentToast) {
        const summary = formatCleanStatsSummary(stats);
        if (summary) showToast(summary, 2800);
      }
      return;
    }
  }

  const pmDoc = astToProseMirrorDoc(ast);
  if (replaceWhole) {
    isDirty = true;
    resetEditorDocument(view, pmDoc);
    const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
    if (mdEl && !currentMarkdownPath) {
      mdEl.value = astToMarkdown(proseMirrorDocToAst(view.state.doc, currentMeta));
    }
  } else {
    view.dispatch(view.state.tr.replaceSelection(pmDoc.slice(0)).scrollIntoView());
    isDirty = true;
    updateOutline(view);
    syncDocTitle(view);
    updateStatusBar(view);
  }
  if (currentMode === "markdown") {
    const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
    if (mdEl) {
      mdEl.value = astToMarkdown(proseMirrorDocToAst(view.state.doc, currentMeta));
      if (currentMarkdownPath) currentMarkdownSource = mdEl.value;
      scheduleMarkdownAutosave(mdEl.value);
      updateStatusBar(view);
    }
  }
  if (!silentToast) {
    const summary = formatCleanStatsSummary(stats);
    if (summary) showToast(summary, 2800);
  }
}

function createNewDocument(view: EditorView): void {
  let backedUp = false;
  if (isDirty && view.state.doc.textContent.trim().length > 0) {
    try {
      const snapshot = proseMirrorDocToAst(view.state.doc, {
        ...currentMeta,
        title: deriveDocTitle(view),
        theme_id: currentThemeId,
      });
      window.localStorage.setItem(AUTOSAVE_KEY, JSON.stringify(snapshot));
      backedUp = true;
    } catch {
      // Ignore storage quota errors
    }
  }
  lastRawPaste = "";
  lastRawHtml = null;
  currentMarkdownPath = null;
  currentMarkdownSource = null;
  currentDocName = t("未命名文档", "Untitled Document");
  currentMeta = { title: currentDocName, theme_id: currentThemeId };
  isDirty = false;
  const emptyDoc = astToProseMirrorDoc({
    type: "doc",
    content: [{ type: "paragraph", content: [] }],
  });
  resetEditorDocument(view, emptyDoc);
  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  if (mdEl) mdEl.value = "";
  if (currentMode === "markdown" && mdEl) {
    mdEl.focus();
  } else {
    view.focus();
  }
  void backedUp;
  showToast(t("已新建文档", "New document"), 2000);
}

function loadDemoDocument(view: EditorView): void {
  lastRawPaste = "";
  lastRawHtml = null;
  currentMarkdownPath = null;
  currentMarkdownSource = null;
  currentDocName = DEMO_AST.meta?.title ?? t("示例文档", "Sample Document");
  currentMeta = { ...DEMO_AST.meta, theme_id: currentThemeId };
  isDirty = false;
  const pmDoc = astToProseMirrorDoc(DEMO_AST);
  resetEditorDocument(view, pmDoc);
  if (currentMode === "markdown") {
    const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
    if (mdEl) mdEl.value = astToMarkdown(DEMO_AST);
  }
  showToast(t("已加载示例文档", "Sample document loaded"), 2000);
}

function pickLocalFile(accept: string, onRead: (filename: string, text: string) => void): void {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = accept;
  input.style.display = "none";
  input.onchange = () => {
    const file = input.files?.[0];
    input.remove();
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => onRead(file.name, String(reader.result ?? ""));
    reader.readAsText(file, "utf-8");
  };
  document.body.appendChild(input);
  input.click();
}

function isDefaultCleanOptions(): boolean {
  return (
    cleanOptions.strip_web_citations &&
    cleanOptions.strip_ai_pleasantries &&
    cleanOptions.normalize_emoji_bullets &&
    cleanOptions.strip_heading_numbers &&
    cleanOptions.absorb_captions &&
    cleanOptions.strip_thinking_blocks &&
    cleanOptions.convert_mermaid_blocks &&
    cleanOptions.clean_inline_code
  );
}

async function applyOpenedTextFile(
  view: EditorView,
  filename: string,
  text: string,
  diskPath: string | null,
  precleanedDoc?: LmDocAst | null
): Promise<void> {
  const base = filename.replace(/\.(md|markdown|txt|html|htm)$/i, "");
  const isHtml = /\.(html|htm)$/i.test(filename);
  const isEditableMd = /\.(md|markdown|txt)$/i.test(filename);
  lastRawPaste = text;
  lastRawHtml = isHtml ? text : null;
  currentMarkdownPath = isEditableMd && diskPath ? diskPath : null;
  currentMarkdownSource = isEditableMd && diskPath ? text : null;

  if (precleanedDoc && isDefaultCleanOptions()) {
    ++cleanEpoch;
    currentDocName = base;
    currentMeta = { ...currentMeta, ...(precleanedDoc.meta ?? {}), theme_id: currentThemeId };
    isDirty = !currentMarkdownPath;
    const pmDoc = astToProseMirrorDoc(precleanedDoc);
    resetEditorDocument(view, pmDoc);
    if (currentMode === "markdown") {
      const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
      if (mdEl) {
        mdEl.value = currentMarkdownPath
          ? (currentMarkdownSource ?? text)
          : astToMarkdown(proseMirrorDocToAst(view.state.doc, currentMeta));
      }
    }
  } else {
    await runCleanAndApply(view, text, isHtml ? text : null, true, base, true);
    if (currentMarkdownPath) {
      isDirty = false;
      syncDocTitle(view);
      const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
      if (mdEl) mdEl.value = currentMarkdownSource ?? text;
    }
  }
  showToast(t(`已打开：${filename}`, `Opened: ${filename}`), 2600);
}

async function importMarkdownFile(view: EditorView): Promise<void> {
  try {
    const resp = await invoke<OpenTextResponse>("open_text_file", {
      prompt: t("选择要打开的 Markdown / 文本文件", "Select a Markdown / Text file"),
    });
    if (resp.cancelled || resp.content == null || !resp.filename) return;
    await applyOpenedTextFile(view, resp.filename, resp.content, resp.path ?? null, resp.document ?? null);
  } catch (err) {
    showToast(t(`打开文件失败：${String(err)}`, `Failed to open file: ${String(err)}`), 5000);
  }
}

async function healLegacyInlineCodeAst(ast: LmDocAst): Promise<LmDocAst> {
  if (!cleanOptions.clean_inline_code) return ast;
  try {
    return await invoke<LmDocAst>("purify_ast", { document: ast });
  } catch {
    return ast;
  }
}

async function applyOpenedProjectText(view: EditorView, filename: string, text: string): Promise<void> {
  try {
    const rawParsed = JSON.parse(text) as LmDocAst;
    if (rawParsed?.type !== "doc" || !Array.isArray(rawParsed.content)) {
      throw new Error(t("不是有效的 LMDoc 项目 JSON 文件", "Invalid LMDoc project JSON file"));
    }
    const parsed = await healLegacyInlineCodeAst(rawParsed);
    currentMarkdownPath = null;
    currentMarkdownSource = null;
    currentDocName = parsed.meta?.title || filename.replace(/\.lmdoc\.json$|\.json$/i, "");
    currentMeta = { ...(parsed.meta ?? {}), title: currentDocName };
    isDirty = false;
    const pmDoc = astToProseMirrorDoc(parsed);
    resetEditorDocument(view, pmDoc);
    if (parsed.meta?.theme_id) {
      void applyTheme(parsed.meta.theme_id, view);
    }
    if (currentMode === "markdown") {
      const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
      if (mdEl) mdEl.value = astToMarkdown(parsed);
    }
    showToast(t(`已打开项目：${filename}`, `Opened project: ${filename}`));
  } catch (err) {
    showToast(t(`打开项目失败：${String(err)}`, `Failed to open project: ${String(err)}`), 5000);
  }
}

async function applyIncomingOpenFile(view: EditorView, resp: OpenTextResponse): Promise<void> {
  if (resp.cancelled || resp.content == null || !resp.filename) return;
  if (/\.(lmdoc\.json|lmdoc|json)$/i.test(resp.filename)) {
    const trimmed = resp.content.trimStart();
    if (trimmed.startsWith("{")) {
      await applyOpenedProjectText(view, resp.filename, resp.content);
      return;
    }
  }
  await applyOpenedTextFile(view, resp.filename, resp.content, resp.path ?? null, resp.document ?? null);
}

function openProjectFile(view: EditorView): void {
  pickLocalFile(".json,.lmdoc.json,application/json", (filename, text) => {
    void applyOpenedProjectText(view, filename, text);
  });
}

async function saveTextDeliverable(
  filename: string,
  content: string
): Promise<{ saved: boolean; path?: string | null }> {
  const resp = await invoke<SaveTextResponse>("save_text_file", { filename, content });
  if (resp.cancelled) {
    return { saved: false };
  }
  const savedName = basenameOf(resp.path) || filename;
  showToast(t(`已保存：${savedName}`, `Saved: ${savedName}`), 2800);
  return { saved: true, path: resp.path ?? null };
}

async function alignWysiwygWithMarkdown(view: EditorView): Promise<void> {
  if (currentMode !== "wysiwyg") {
    showToast(t("已在 Markdown 模式", "Already in Markdown mode"), 2000);
    return;
  }
  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  const sourceMd = currentMarkdownSource ?? (mdEl && mdEl.value.length > 0 ? mdEl.value : null);
  if (sourceMd === null) {
    showToast(t("无可对齐的 Markdown 源码", "No Markdown source to sync"), 2400);
    return;
  }
  try {
    if (mdEl) mdEl.value = sourceMd;
    typographyOverrides.lineHeight = "";
    typographyOverrides.firstLineIndent = "";
    syncWordTypographyControls(currentThemeBundle.spec.body.first_line_indent_chars > 0);
    applyTypographyOverrides({}, view);
    await syncMarkdownIntoEditor(view);
    await applyTheme(currentThemeId, view);
    syncDocTitle(view);
    updateStatusBar(view);
    showToast(t("已与 Markdown 对齐", "Synced with Markdown"), 2400);
  } catch (err) {
    showToast(t(`对齐失败：${String(err)}`, `Sync failed: ${String(err)}`), 4500);
  }
}

async function saveMarkdownChanges(view: EditorView): Promise<void> {
  if (currentMode !== "markdown") {
    showToast(t("请先切换至 Markdown 模式再保存 .md", "Switch to Markdown mode to save .md"), 3000);
    return;
  }
  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  if (!mdEl) return;
  const content = mdEl.value;
  const targetName = currentMarkdownPath ?? `${sanitizeBaseName(deriveDocTitle(view))}.md`;
  const res = await saveTextDeliverable(targetName, content);
  if (res.saved) {
    if (res.path) currentMarkdownPath = res.path;
    currentMarkdownSource = content;
    isDirty = false;
    syncDocTitle(view);
  }
}

async function saveProjectFile(view: EditorView): Promise<void> {
  if (currentMode === "markdown") await syncMarkdownIntoEditor(view);
  const ast = proseMirrorDocToAst(view.state.doc, {
    ...currentMeta,
    title: deriveDocTitle(view),
    theme_id: currentThemeId,
  });
  const base = sanitizeBaseName(deriveDocTitle(view));
  const res = await saveTextDeliverable(`${base}.lmdoc.json`, JSON.stringify(ast, null, 2));
  if (res.saved) {
    isDirty = false;
    syncDocTitle(view);
  }
}

async function exportMarkdownFile(view: EditorView): Promise<void> {
  if (currentMode === "markdown") await syncMarkdownIntoEditor(view);
  const ast = proseMirrorDocToAst(view.state.doc, currentMeta);
  const md = astToMarkdown(ast);
  const base = sanitizeBaseName(deriveDocTitle(view));
  await saveTextDeliverable(`${base}.md`, md);
}

let cachedInlinedKatexCss: string | null = null;

function arrayBufferToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf);
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    bin += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(bin);
}

async function collectInlinedKatexCss(): Promise<string> {
  if (cachedInlinedKatexCss !== null) return cachedInlinedKatexCss;
  const rules: string[] = [];
  const fontUrlRe = /url\((["']?)([^)"']+\.(?:woff2|woff|ttf)(?:[?#][^)"']*)?)\1\)/gi;
  const fontCache = new Map<string, string>();

  const inlineFontUrls = async (cssText: string, baseHref: string): Promise<string> => {
    const matches = [...cssText.matchAll(fontUrlRe)];
    if (matches.length === 0) return cssText;
    let out = cssText;
    for (const m of matches) {
      const rawUrl = m[2];
      if (rawUrl.startsWith("data:")) continue;
      const absUrl = new URL(rawUrl, baseHref).href;
      let dataUri = fontCache.get(absUrl);
      if (!dataUri) {
        try {
          const resp = await fetch(absUrl);
          if (resp.ok) {
            const buf = await resp.arrayBuffer();
            const mime = absUrl.includes(".woff2")
              ? "font/woff2"
              : absUrl.includes(".woff")
                ? "font/woff"
                : "font/ttf";
            dataUri = `data:${mime};base64,${arrayBufferToBase64(buf)}`;
            fontCache.set(absUrl, dataUri);
          }
        } catch {
          // Ignore unreachable font assets
        }
      }
      if (dataUri) {
        out = out.split(m[0]).join(`url("${dataUri}")`);
      }
    }
    return out;
  };

  for (const sheet of Array.from(document.styleSheets)) {
    let cssRules: CSSRuleList;
    try {
      cssRules = sheet.cssRules;
    } catch {
      continue;
    }
    const baseHref = sheet.href || window.location.href;
    for (const rule of Array.from(cssRules)) {
      const txt = rule.cssText;
      if (txt.includes(".katex") || (txt.startsWith("@font-face") && txt.includes("KaTeX"))) {
        rules.push(await inlineFontUrls(txt, baseHref));
      }
    }
  }
  cachedInlinedKatexCss = rules.join("\n");
  return cachedInlinedKatexCss;
}

async function buildSelfContainedHtmlForExport(view: EditorView): Promise<string> {
  const title = deriveDocTitle(view);
  const extraCss = await collectInlinedKatexCss();
  const resolvedInnerHtml = await resolveCachedImagesInHtml(view.dom);
  return buildStandaloneHtml(
    title,
    resolvedInnerHtml,
    currentThemeBundle.css,
    currentThemeBundle.spec.table.three_line_table,
    currentThemeBundle.spec.headings[0]?.numbering_format ?? "none",
    {
      paper: currentThemeBundle.spec.paper,
      extraCss,
      lineHeightOverride: typographyOverrides.lineHeight || undefined,
      firstLineIndentOverride: typographyOverrides.firstLineIndent || undefined,
      inlineCodeBox: Boolean(currentThemeBundle.spec.code.inline_code_box),
    }
  );
}

async function exportHtmlFile(view: EditorView): Promise<void> {
  if (currentMode === "markdown") await syncMarkdownIntoEditor(view);
  const base = sanitizeBaseName(deriveDocTitle(view));
  const html = await buildSelfContainedHtmlForExport(view);
  await saveTextDeliverable(`${base}.html`, html);
}

async function pasteFromClipboardAndClean(view: EditorView): Promise<void> {
  try {
    let plain = "";
    let html: string | null = null;
    const imageBlobs: Blob[] = [];

    if (navigator.clipboard?.read) {
      try {
        const items = await navigator.clipboard.read();
        for (const item of items) {
          if (!html && item.types.includes("text/html")) {
            const blob = await item.getType("text/html");
            const text = await blob.text();
            if (text.trim()) html = text;
          }
          if (!plain && item.types.includes("text/plain")) {
            const blob = await item.getType("text/plain");
            plain = await blob.text();
          }
          const imgType = item.types.find((tp) => tp.startsWith("image/"));
          if (imgType) {
            imageBlobs.push(await item.getType(imgType));
          }
        }
      } catch {
        // Fall through to readText() when rich clipboard read is restricted
      }
    }

    if (!plain.trim() && !html?.trim() && imageBlobs.length > 0 && currentMode === "wysiwyg") {
      await insertImageFilesAt(view, imageBlobs);
      return;
    }

    if (!plain && !html && navigator.clipboard?.readText) {
      plain = await navigator.clipboard.readText();
    }

    if (!plain.trim() && !html?.trim()) {
      showToast(t("剪贴板为空", "Clipboard is empty"), 2000);
      return;
    }

    lastRawPaste = plain;
    lastRawHtml = html;
    await runCleanAndApply(view, plain, html, replaceFullOnPaste);
  } catch {
    showToast(t("请按 ⌘/Ctrl+V 粘贴", "Press ⌘/Ctrl+V to paste"), 2400);
    view.focus();
  }
}

function isImageFile(file: Blob): boolean {
  if (file.type && file.type.startsWith("image/")) return true;
  const name = (file as File).name ?? "";
  return /\.(png|jpe?g|webp|gif|bmp|svg)$/i.test(name);
}

async function insertImageFilesAt(
  view: EditorView,
  files: Blob[],
  insertPos?: number
): Promise<void> {
  const validFiles = files.filter(isImageFile);
  if (validFiles.length === 0) return;

  const nodes: PMNode[] = [];
  const names: string[] = [];
  for (const file of validFiles) {
    try {
      const cacheUri = await storeImageFileInCache(file);
      const rawName = (file as File).name || t("粘贴图片", "Pasted Image");
      const base = rawName.replace(/\.[^.]+$/, "") || t("图片", "Image");
      names.push(rawName);
      nodes.push(
        lmdocSchema.nodes.figure.create({
          src: cacheUri,
          alt: base,
          caption: null,
          diagram_kind: null,
          diagram_source: null,
          width_pct: null,
          align: "center",
        })
      );
    } catch (err) {
      showToast(t(`图片处理失败：${String(err)}`, `Image failed: ${String(err)}`), 4000);
    }
  }
  if (nodes.length === 0) return;

  let tr = view.state.tr;
  if (typeof insertPos === "number" && insertPos >= 0 && insertPos <= tr.doc.content.size) {
    const $pos = tr.doc.resolve(insertPos);
    const blockPos = $pos.depth > 0 ? $pos.after(1) : insertPos;
    tr = tr.insert(Math.min(blockPos, tr.doc.content.size), nodes).scrollIntoView();
  } else if (nodes.length === 1) {
    tr = tr.replaceSelectionWith(nodes[0]).scrollIntoView();
  } else {
    const pos = tr.selection.to;
    tr = tr.insert(pos, nodes).scrollIntoView();
  }
  view.dispatch(tr);
  view.focus();
  void names;
  showToast(
    nodes.length === 1
      ? t("已插入图片", "Image inserted")
      : t(`已插入 ${nodes.length} 张图片`, `Inserted ${nodes.length} images`),
    2200
  );
}

function insertLocalImage(view: EditorView): void {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = "image/png,image/jpeg,image/webp,image/gif,image/bmp";
  input.multiple = true;
  input.style.display = "none";
  input.onchange = () => {
    const files = input.files ? Array.from(input.files) : [];
    input.remove();
    if (files.length === 0) return;
    void insertImageFilesAt(view, files);
  };
  document.body.appendChild(input);
  input.click();
}

function deriveAltFromImageUrl(url: string): string {
  try {
    const parsed = new URL(url);
    const lastSeg = parsed.pathname.split("/").filter(Boolean).pop() ?? "";
    const decoded = decodeURIComponent(lastSeg).replace(/\.[^.]+$/, "").trim();
    return decoded || t("图片", "Image");
  } catch {
    return t("图片", "Image");
  }
}

function insertRemoteImage(view: EditorView): void {
  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  const savedSelection =
    currentMode === "markdown" && mdEl
      ? mdEl.value.slice(mdEl.selectionStart, mdEl.selectionEnd).trim()
      : "";

  openInputModal({
    title: t("插入网络图片", "Insert Image URL"),
    placeholder: "https://...",
    confirmLabel: t("插入", "Insert"),
    onConfirm: (raw) => {
      const url = raw.trim();
      if (!url) return;
      if (!/^https?:\/\/\S+$/i.test(url)) {
        showToast(t("请输入有效的图片链接", "Enter a valid image URL"), 2600);
        return;
      }
      const defaultAlt = deriveAltFromImageUrl(url);
      if (currentMode === "markdown") {
        if (!mdEl) return;
        const alt = savedSelection && !savedSelection.includes("\n") ? savedSelection : defaultAlt;
        insertTextIntoMarkdownEditor(mdEl, `![${alt}](${url})`);
        isDirty = true;
        if (currentMarkdownPath) currentMarkdownSource = mdEl.value;
        scheduleMarkdownAutosave(mdEl.value);
        updateStatusBar(view);
        showToast(t("已插入图片", "Image inserted"), 2200);
        return;
      }
      const fig = lmdocSchema.nodes.figure.create({
        src: url,
        alt: defaultAlt,
        caption: null,
        diagram_kind: null,
        diagram_source: null,
        width_pct: null,
        align: "center",
      });
      view.dispatch(view.state.tr.replaceSelectionWith(fig).scrollIntoView());
      view.focus();
      showToast(t("已插入图片", "Image inserted"), 2200);
    },
  });
}

function openRawTextModal(title: string, content: string): void {
  const backdrop = document.getElementById("lmdoc-modal-backdrop");
  const titleEl = document.getElementById("lmdoc-modal-title");
  const bodyEl = document.getElementById("lmdoc-modal-body");
  if (!backdrop || !titleEl || !bodyEl) return;
  titleEl.textContent = title;
  bodyEl.textContent = content || t("尚未捕获粘贴或导入的原始文本", "No pasted or imported raw text captured yet");
  backdrop.style.display = "flex";
}

function mountOutlinePanel(panel: HTMLElement, view: EditorView): void {
  panel.innerHTML = `<div class="lmdoc-panel-header"><h3 class="lmdoc-panel-title">${t(
    "文档章节目录",
    "Document Outline"
  )}</h3><button type="button" id="outline-close-btn" class="lmdoc-btn lmdoc-btn-xs" title="${t(
    "收起目录 (⌘/Ctrl+\\)",
    "Hide Outline (⌘/Ctrl+\\)"
  )}">×</button></div>`;
  const closeBtn = panel.querySelector<HTMLButtonElement>("#outline-close-btn");
  if (closeBtn) {
    closeBtn.onclick = () => {
      showOutline = false;
      syncOutlineSidebar();
    };
  }
  const outlineList = document.createElement("div");
  outlineList.id = "lmdoc-outline";
  outlineList.className = "lmdoc-outline-list";
  panel.appendChild(outlineList);
  updateOutline(view);
}

function checkDraftRecovery(view: EditorView): void {
  try {
    const banner = document.getElementById("draft-banner");
    const textEl = document.getElementById("draft-banner-text");
    const restoreBtn = document.getElementById("draft-restore-btn");
    const dismissBtn = document.getElementById("draft-dismiss-btn");
    if (!banner || !restoreBtn || !dismissBtn) return;

    const rawMd = window.localStorage.getItem(AUTOSAVE_MD_KEY);
    if (rawMd) {
      const parsedMd = JSON.parse(rawMd) as { title?: string; theme_id?: string; markdown?: string };
      if (typeof parsedMd.markdown === "string" && parsedMd.markdown.trim().length > 0) {
        const title = parsedMd.title || t("未命名 Markdown 草稿", "Untitled Markdown Draft");
        if (textEl) {
          textEl.textContent = t(`发现未保存草稿：${title}`, `Unsaved draft: ${title}`);
        }
        banner.style.display = "flex";
        restoreBtn.onclick = async () => {
          currentDocName = title;
          isDirty = true;
          const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
          if (mdEl) mdEl.value = parsedMd.markdown ?? "";
          await syncMarkdownIntoEditor(view);
          if (parsedMd.theme_id) void applyTheme(parsedMd.theme_id, view);
          banner.style.display = "none";
          showToast(t("已恢复草稿", "Draft restored"), 2200);
        };
        dismissBtn.onclick = () => {
          banner.style.display = "none";
          window.localStorage.removeItem(AUTOSAVE_MD_KEY);
        };
        return;
      }
    }

    const raw = window.localStorage.getItem(AUTOSAVE_KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw) as LmDocAst;
    if (parsed?.type !== "doc" || !Array.isArray(parsed.content) || parsed.content.length === 0) return;
    const title = parsed.meta?.title || t("未命名草稿", "Untitled");
    if (textEl) {
      textEl.textContent = t(`发现未保存草稿：${title}`, `Unsaved draft: ${title}`);
    }
    banner.style.display = "flex";
    restoreBtn.onclick = async () => {
      const healed = await healLegacyInlineCodeAst(parsed);
      currentDocName = title;
      currentMeta = { ...(healed.meta ?? {}), title };
      isDirty = true;
      const pmDoc = astToProseMirrorDoc(healed);
      resetEditorDocument(view, pmDoc);
      if (healed.meta?.theme_id) {
        void applyTheme(healed.meta.theme_id, view);
      }
      banner.style.display = "none";
      showToast(t("已恢复草稿", "Draft restored"), 2200);
    };
    dismissBtn.onclick = () => {
      banner.style.display = "none";
      window.localStorage.removeItem(AUTOSAVE_KEY);
    };
  } catch {
    // Ignore corrupt draft
  }
}

async function hydrateRenderedMermaidPngs(view: EditorView, ast: LmDocAst): Promise<void> {
  const figureEls = Array.from(view.dom.querySelectorAll<HTMLElement>("figure.lmdoc-figure"));
  let domIdx = 0;
  const walk = async (blocks: LmDocAst["content"]): Promise<void> => {
    for (const block of blocks) {
      if (block.type === "figure") {
        const el = figureEls[domIdx++];
        const isVectorDiagram = block.diagram_kind === "mermaid" || block.diagram_kind === "svg";
        if (!el || !isVectorDiagram || block.src) continue;
        if (el.dataset.renderedPng) {
          block.src = el.dataset.renderedPng;
          continue;
        }
        const svgEl = el.querySelector<SVGSVGElement>(".lmdoc-mermaid-svg svg");
        if (svgEl) {
          const png = await rasterizeSvgToPngDataUrl(svgEl);
          if (png) block.src = png;
        }
      } else if (Array.isArray(block.content)) {
        await walk(block.content);
      } else if (Array.isArray(block.items)) {
        for (const item of block.items) {
          if (Array.isArray(item?.content)) await walk(item.content);
        }
      }
    }
  };
  await walk(ast.content);
}

interface ExportPdfResponse {
  cancelled: boolean;
  pdf_path?: string | null;
  pdf_backend?: string | null;
}

async function runExportPdf(view: EditorView): Promise<void> {
  if (currentMode === "markdown") await syncMarkdownIntoEditor(view);
  try {
    showToast(t("正在导出 PDF…", "Exporting PDF…"), 2000);
    const base = sanitizeBaseName(deriveDocTitle(view));
    const html = await buildSelfContainedHtmlForExport(view);
    const resp = await invoke<ExportPdfResponse>("export_pdf", {
      html,
      presetId: currentThemeId,
      outputPath: `${base}.pdf`,
    });
    if (resp.cancelled) return;
    const savedName = basenameOf(resp.pdf_path) || `${base}.pdf`;
    showToast(t(`已保存：${savedName}`, `Saved: ${savedName}`), 2800);
  } catch (err) {
    showToast(t(`PDF 导出失败：${String(err)}`, `PDF export failed: ${String(err)}`), 5000);
  }
}

async function runNativePrint(view: EditorView): Promise<void> {
  if (currentMode === "markdown") await syncMarkdownIntoEditor(view);
  try {
    await invoke("print_document");
  } catch (err) {
    try {
      window.print();
    } catch {
      showToast(t(`打印失败：${String(err)}`, `Print failed: ${String(err)}`), 4000);
    }
  }
}

function hasRemoteImages(blocks: LmDocAst["content"]): boolean {
  for (const b of blocks) {
    if (b.type === "figure" && typeof b.src === "string" && /^https?:\/\//i.test(b.src)) {
      return true;
    }
    if (Array.isArray(b.content) && hasRemoteImages(b.content)) return true;
    if (Array.isArray(b.items)) {
      for (const item of b.items) {
        if (Array.isArray(item?.content) && hasRemoteImages(item.content)) return true;
      }
    }
  }
  return false;
}

async function runExport(view: EditorView): Promise<void> {
  if (currentMode === "markdown") await syncMarkdownIntoEditor(view);
  const ast = proseMirrorDocToAst(view.state.doc, {
    ...currentMeta,
    title: deriveDocTitle(view),
    theme_id: currentThemeId,
  });
  await hydrateRenderedMermaidPngs(view, ast);
  if (hasRemoteImages(ast.content)) {
    showToast(t("正在导出 Word…", "Exporting Word…"), 2000);
  }

  const baseDir = currentMarkdownPath
    ? currentMarkdownPath.replace(/[\\/][^\\/]+$/, "") || null
    : null;

  try {
    const base = sanitizeBaseName(deriveDocTitle(view));
    const resp = await invoke<ExportResponse>("export_docx", {
      document: ast,
      presetId: currentThemeId,
      outputPath: `${base}.docx`,
      baseDir,
    });
    if (resp.cancelled) return;
    const savedName = basenameOf(resp.docx_path) || `${base}.docx`;
    showToast(t(`已保存：${savedName}`, `Saved: ${savedName}`), 2800);
  } catch (err) {
    showToast(t(`导出失败：${String(err)}`, `Export failed: ${String(err)}`), 5000);
  }
}

function mountEditor(): EditorView {
  const mount = document.getElementById("editor");
  if (!mount) throw new Error("Missing #editor mount element");

  const initialDoc = astToProseMirrorDoc({
    type: "doc",
    content: [{ type: "paragraph", content: [] }],
  });
  const state = EditorState.create({
    doc: initialDoc,
    plugins: [
      history(),
      ...createTablePlugins(),
      keymap({
        "Mod-z": undo,
        "Mod-y": redo,
        "Shift-Mod-z": redo,
        "Mod-b": toggleMark(lmdocSchema.marks.bold),
        "Mod-i": toggleMark(lmdocSchema.marks.italic),
        "Mod-u": toggleMark(lmdocSchema.marks.underline),
        "Mod-Shift-s": toggleMark(lmdocSchema.marks.strike),
        "Mod-e": toggleMark(lmdocSchema.marks.code),
        "Mod-Shift-h": toggleMark(lmdocSchema.marks.highlight, { color: "#FEF08A" }),
        "Mod-k": toggleLink,
        "Mod-Alt-0": setBlockType(lmdocSchema.nodes.paragraph),
        "Mod-Alt-1": setBlockType(lmdocSchema.nodes.heading, { level: 1 }),
        "Mod-Alt-2": setBlockType(lmdocSchema.nodes.heading, { level: 2 }),
        "Mod-Alt-3": setBlockType(lmdocSchema.nodes.heading, { level: 3 }),
        "Mod-Alt-4": setBlockType(lmdocSchema.nodes.heading, { level: 4 }),
        "Mod-Shift-7": toggleOrderedList,
        "Mod-Shift-8": toggleBulletList,
        "Mod-Shift-9": wrapBlockquote,
        Enter: splitListItem,
        "Mod-Enter": (_state, _dispatch, view) => (view ? insertPageBreak(view) : false),
        Tab: chainCommands(goToNextCell(1), indentListItem),
        "Shift-Tab": chainCommands(goToNextCell(-1), outdentListItem),
      }),
      keymap(baseKeymap),
      createHeadingNumberingPlugin(extractHeadingFormats(currentThemeBundle.spec)),
      createA4PaginationPlugin({
        pageContentHeightPx: Math.round((297 - 50.8) * MM_TO_PX),
        headerText: "LMDoc",
        onPageCountChange(count) {
          totalPages = count;
          updateStatusBar(view);
        },
      }),
    ],
  });

  const view = new EditorView(mount, {
    state,
    nodeViews: {
      math_inline(node, v, getPos) {
        return new MathNodeView(node, v, getPos);
      },
      math_block(node, v, getPos) {
        return new MathNodeView(node, v, getPos);
      },
      figure(node, v, getPos) {
        return new FigureNodeView(node, v, getPos);
      },
    },
    dispatchTransaction(tr) {
      const nextState = view.state.apply(tr);
      view.updateState(nextState);
      updateToolbarState(view);
      if (tr.docChanged) {
        isDirty = true;
        scheduleDerivedUiUpdate(view);
        scheduleAutosave(view);
      }
    },
    handleDOMEvents: {
      paste(editorView, event) {
        const dt = event.clipboardData;
        if (!dt) return false;
        const plain = dt.getData("text/plain");
        const html = dt.getData("text/html") || null;

        const imageFiles: File[] = [];
        if (dt.items) {
          for (const item of Array.from(dt.items)) {
            if (item.kind === "file" && item.type.startsWith("image/")) {
              const f = item.getAsFile();
              if (f) imageFiles.push(f);
            }
          }
        } else if (dt.files) {
          for (const f of Array.from(dt.files)) {
            if (isImageFile(f)) imageFiles.push(f);
          }
        }

        if (imageFiles.length > 0 && !plain.trim()) {
          event.preventDefault();
          void insertImageFilesAt(editorView, imageFiles);
          return true;
        }

        if (!plain && !html) return false;

        lastRawPaste = plain || html || "";
        lastRawHtml = html;
        event.preventDefault();
        void runCleanAndApply(editorView, plain, html, replaceFullOnPaste);
        return true;
      },
      dragover(_editorView, event) {
        const dt = event.dataTransfer;
        if (!dt || !Array.from(dt.types ?? []).includes("Files")) return false;
        event.preventDefault();
        dt.dropEffect = "copy";
        mount.classList.add("is-dragover");
        return true;
      },
      dragleave() {
        mount.classList.remove("is-dragover");
        return false;
      },
      drop(editorView, event) {
        mount.classList.remove("is-dragover");
        const dt = event.dataTransfer;
        if (!dt || !dt.files || dt.files.length === 0) return false;
        const imageFiles = Array.from(dt.files).filter(isImageFile);
        if (imageFiles.length === 0) return false;
        event.preventDefault();
        const coords = editorView.posAtCoords({ left: event.clientX, top: event.clientY });
        void insertImageFilesAt(editorView, imageFiles, coords?.pos);
        return true;
      },
    },
  });

  return view;
}

function toggleCleanOption(key: keyof CleanOptions, view: EditorView): void {
  cleanOptions[key] = !cleanOptions[key];
  if (lastRawPaste) {
    void runCleanAndApply(view, lastRawPaste, lastRawHtml, true);
  }
}

function setupMenubar(container: HTMLElement, view: EditorView): MenubarController {
  menubarCtrl?.destroy();
  return mountMenubar(container, {
    onZoomChange: (setting) => applyZoom(setting, view),
    onModeChange: (mode) => void switchEditorMode(mode, view),
    onToggleOutline: () => {
      showOutline = !showOutline;
      syncOutlineSidebar(view);
    },
    onToggleColorScheme: () => applyColorScheme(currentColorScheme === "dark" ? "light" : "dark"),
    onToggleLocale: () => {
      toggleLocale();
    },
    groups: [
      {
        id: "file",
        label: t("文件", "File"),
        items: [
          { label: t("新建", "New"), shortcut: "⌘/Ctrl+N", run: () => createNewDocument(view) },
          { label: t("打开 Markdown…", "Open Markdown…"), shortcut: "⌘/Ctrl+O", run: () => void importMarkdownFile(view) },
          { label: t("保存 Markdown", "Save Markdown"), shortcut: "⌘/Ctrl+S", run: () => void saveMarkdownChanges(view) },
          { label: t("对齐 Markdown", "Sync from Markdown"), run: () => void alignWysiwygWithMarkdown(view) },
          { label: t("打开项目…", "Open Project…"), run: () => openProjectFile(view) },
          { label: t("保存项目", "Save Project"), run: () => void saveProjectFile(view) },
          { divider: true },
          { label: t("导出 Word (.docx)", "Export Word (.docx)"), shortcut: "⌘/Ctrl+⇧+E", run: () => void runExport(view) },
          { label: t("导出 PDF (.pdf)", "Export PDF (.pdf)"), shortcut: "⌘/Ctrl+⇧+P", run: () => void runExportPdf(view) },
          { label: t("导出 Markdown (.md)", "Export Markdown (.md)"), run: () => void exportMarkdownFile(view) },
          { label: t("导出 HTML (.html)", "Export HTML (.html)"), run: () => void exportHtmlFile(view) },
          { divider: true },
          { label: t("示例文档", "Sample Document"), run: () => loadDemoDocument(view) },
          { label: t("打印", "Print"), shortcut: "⌘/Ctrl+P", run: () => void runNativePrint(view) },
        ],
      },
      {
        id: "edit",
        label: t("编辑", "Edit"),
        items: [
          {
            label: t("撤销", "Undo"),
            shortcut: "⌘/Ctrl+Z",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                mdEl?.focus();
                document.execCommand("undo");
              } else {
                undo(view.state, view.dispatch);
              }
            },
          },
          {
            label: t("重做", "Redo"),
            shortcut: "⌘/Ctrl+Y",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                mdEl?.focus();
                document.execCommand("redo");
              } else {
                redo(view.state, view.dispatch);
              }
            },
          },
          { divider: true },
          { label: t("查找…", "Find…"), shortcut: "⌘/Ctrl+F", run: () => findReplaceCtrl?.open(false) },
          { label: t("查找与替换…", "Find & Replace…"), shortcut: "⌘/Ctrl+H", run: () => findReplaceCtrl?.open(true) },
          { divider: true },
          { label: t("粘贴清洗", "Paste & Clean"), run: () => void pasteFromClipboardAndClean(view) },
        ],
      },
      {
        id: "clean",
        label: t("清洗", "Clean"),
        items: [
          {
            label: t("去除引用角标", "Strip Citations"),
            checked: () => cleanOptions.strip_web_citations,
            run: () => toggleCleanOption("strip_web_citations", view),
          },
          {
            label: t("去除 AI 客套", "Strip AI Filler"),
            checked: () => cleanOptions.strip_ai_pleasantries,
            run: () => toggleCleanOption("strip_ai_pleasantries", view),
          },
          {
            label: t("去除思考块", "Strip <think> Blocks"),
            checked: () => cleanOptions.strip_thinking_blocks,
            run: () => toggleCleanOption("strip_thinking_blocks", view),
          },
          {
            label: t("规范 Emoji 列表", "Normalize Emoji Lists"),
            checked: () => cleanOptions.normalize_emoji_bullets,
            run: () => toggleCleanOption("normalize_emoji_bullets", view),
          },
          {
            label: t("去除标题序号", "Strip Heading Numbers"),
            checked: () => cleanOptions.strip_heading_numbers,
            run: () => toggleCleanOption("strip_heading_numbers", view),
          },
          {
            label: t("吸纳图注表注", "Absorb Captions"),
            checked: () => cleanOptions.absorb_captions,
            run: () => toggleCleanOption("absorb_captions", view),
          },
          {
            label: t("清理伪代码", "Clean Inline Code"),
            checked: () => cleanOptions.clean_inline_code,
            run: () => toggleCleanOption("clean_inline_code", view),
          },
          {
            label: t("渲染 Mermaid", "Render Mermaid"),
            checked: () => cleanOptions.convert_mermaid_blocks,
            run: () => toggleCleanOption("convert_mermaid_blocks", view),
          },
          { divider: true },
          {
            label: t("粘贴替换全文", "Replace Document on Paste"),
            checked: () => replaceFullOnPaste,
            run: () => {
              replaceFullOnPaste = !replaceFullOnPaste;
            },
          },
          {
            label: t("重新清洗", "Re-clean"),
            run: () => {
              if (!lastRawPaste) {
                showToast(t("无可重洗的原始文本", "No raw text to re-clean"), 2200);
                return;
              }
              void runCleanAndApply(view, lastRawPaste, lastRawHtml, true);
            },
          },
          {
            label: t("查看原文", "View Raw Text"),
            run: () => openRawTextModal(t("原始文本", "Raw Text"), lastRawPaste),
          },
        ],
      },
      {
        id: "format",
        label: t("格式", "Format"),
        items: [
          {
            label: t("正文", "Normal"),
            shortcut: "⌘/Ctrl+Alt+0",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) prefixMarkdownLine(mdEl, "");
                return;
              }
              setBlockType(lmdocSchema.nodes.paragraph)(view.state, view.dispatch);
            },
          },
          {
            label: t("标题 1", "Heading 1"),
            shortcut: "⌘/Ctrl+Alt+1",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) prefixMarkdownLine(mdEl, "# ");
                return;
              }
              setBlockType(lmdocSchema.nodes.heading, { level: 1 })(view.state, view.dispatch);
            },
          },
          {
            label: t("标题 2", "Heading 2"),
            shortcut: "⌘/Ctrl+Alt+2",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) prefixMarkdownLine(mdEl, "## ");
                return;
              }
              setBlockType(lmdocSchema.nodes.heading, { level: 2 })(view.state, view.dispatch);
            },
          },
          {
            label: t("标题 3", "Heading 3"),
            shortcut: "⌘/Ctrl+Alt+3",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) prefixMarkdownLine(mdEl, "### ");
                return;
              }
              setBlockType(lmdocSchema.nodes.heading, { level: 3 })(view.state, view.dispatch);
            },
          },
          {
            label: t("标题 4", "Heading 4"),
            shortcut: "⌘/Ctrl+Alt+4",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) prefixMarkdownLine(mdEl, "#### ");
                return;
              }
              setBlockType(lmdocSchema.nodes.heading, { level: 4 })(view.state, view.dispatch);
            },
          },
          { divider: true },
          {
            label: t("加粗", "Bold"),
            shortcut: "⌘/Ctrl+B",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "**", "**", t("加粗文本", "bold text"));
                return;
              }
              toggleMark(lmdocSchema.marks.bold)(view.state, view.dispatch);
            },
          },
          {
            label: t("斜体", "Italic"),
            shortcut: "⌘/Ctrl+I",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "*", "*", t("斜体文本", "italic text"));
                return;
              }
              toggleMark(lmdocSchema.marks.italic)(view.state, view.dispatch);
            },
          },
          {
            label: t("下划线", "Underline"),
            shortcut: "⌘/Ctrl+U",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "<u>", "</u>", t("下划线文本", "underlined"));
                return;
              }
              toggleMark(lmdocSchema.marks.underline)(view.state, view.dispatch);
            },
          },
          {
            label: t("删除线", "Strikethrough"),
            shortcut: "⌘/Ctrl+⇧+S",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "~~", "~~", t("删除线文本", "strikethrough"));
                return;
              }
              toggleMark(lmdocSchema.marks.strike)(view.state, view.dispatch);
            },
          },
          {
            label: t("高亮", "Highlight"),
            shortcut: "⌘/Ctrl+⇧+H",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "==", "==", t("高亮文本", "highlighted"));
                return;
              }
              toggleMark(lmdocSchema.marks.highlight, { color: "#FEF08A" })(view.state, view.dispatch);
            },
          },
          {
            label: t("清除格式", "Clear Formatting"),
            run: () => {
              if (currentMode === "markdown") {
                showToast(t("源码模式请直接删除标记符号", "Remove syntax directly in source mode"), 2400);
                return;
              }
              clearInlineFormatting(view);
            },
          },
        ],
      },
      {
        id: "insert",
        label: t("插入", "Insert"),
        items: [
          {
            label: t("表格", "Table"),
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) {
                  insertTextIntoMarkdownEditor(
                    mdEl,
                    t(
                      "\n| 列 1 | 列 2 | 列 3 |\n| --- | --- | --- |\n| 内容 | 内容 | 内容 |\n| 内容 | 内容 | 内容 |\n",
                      "\n| Col 1 | Col 2 | Col 3 |\n| --- | --- | --- |\n| Cell | Cell | Cell |\n| Cell | Cell | Cell |\n"
                    )
                  );
                }
                return;
              }
              insertDefaultTable(view);
            },
          },
          {
            label: t("本地图片", "Local Image"),
            run: () => {
              if (currentMode === "markdown") {
                showToast(t("请切换至精排视图插入本地图片", "Switch to WYSIWYG to insert local images"), 2600);
                return;
              }
              insertLocalImage(view);
            },
          },
          {
            label: t("网络图片", "Remote Image"),
            run: () => insertRemoteImage(view),
          },
          {
            label: t("行内公式", "Inline Formula"),
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "$", "$", "E = mc^2");
                return;
              }
              const node = lmdocSchema.nodes.math_inline.create({ latex: "E = mc^2" });
              view.dispatch(view.state.tr.replaceSelectionWith(node));
            },
          },
          {
            label: t("块级公式", "Block Formula"),
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) {
                  insertTextIntoMarkdownEditor(
                    mdEl,
                    String.raw`
$$
\int_a^b f(x)\,dx
$$
`
                  );
                }
                return;
              }
              const node = lmdocSchema.nodes.math_block.create({ latex: String.raw`\int_a^b f(x)\,dx` });
              view.dispatch(view.state.tr.replaceSelectionWith(node));
            },
          },
          {
            label: t("Mermaid 图", "Mermaid Diagram"),
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) {
                  insertTextIntoMarkdownEditor(
                    mdEl,
                    t(
                      "\n```mermaid\ngraph LR\n  A[开始] --> B[结束]\n```\n",
                      "\n```mermaid\ngraph LR\n  A[Start] --> B[End]\n```\n"
                    )
                  );
                }
                return;
              }
              insertDefaultMermaid(view);
            },
          },
          { divider: true },
          {
            label: t("代码块", "Code Block"),
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "\n```\n", "\n```\n", t("// 代码", "// code"));
                return;
              }
              toggleCodeBlock(view.state, view.dispatch);
            },
          },
          {
            label: t("引用", "Blockquote"),
            shortcut: "⌘/Ctrl+⇧+9",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) prefixMarkdownLine(mdEl, "> ");
                return;
              }
              wrapBlockquote(view.state, view.dispatch);
            },
          },
          {
            label: t("提示块", "Callout"),
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) insertTextIntoMarkdownEditor(mdEl, t("\n> [!NOTE]\n> 提示内容\n", "\n> [!NOTE]\n> Callout note\n"));
                return;
              }
              wrapCallout(view.state, view.dispatch);
            },
          },
          {
            label: t("链接", "Link"),
            shortcut: "⌘/Ctrl+K",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) wrapMarkdownSelection(mdEl, "[", "](https://)", t("链接文字", "link text"));
                return;
              }
              toggleLink(view.state, view.dispatch, view);
            },
          },
          { divider: true },
          {
            label: t("分页符", "Page Break"),
            shortcut: "⌘/Ctrl+Enter",
            run: () => {
              if (currentMode === "markdown") {
                const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
                if (mdEl) insertTextIntoMarkdownEditor(mdEl, "\n\n\\pagebreak\n\n");
                return;
              }
              insertPageBreak(view);
            },
          },
        ],
      },
      {
        id: "view",
        label: t("视图", "View"),
        items: () => [
          {
            label: t("精排视图", "WYSIWYG"),
            shortcut: "⌘/Ctrl+/",
            checked: () => currentMode === "wysiwyg",
            run: () => void switchEditorMode("wysiwyg", view),
          },
          {
            label: t("Markdown 源码", "Markdown Source"),
            shortcut: "⌘/Ctrl+/",
            checked: () => currentMode === "markdown",
            run: () => void switchEditorMode("markdown", view),
          },
          { divider: true },
          {
            label: t("章节目录", "Outline"),
            shortcut: "⌘/Ctrl+\\",
            checked: () => showOutline,
            run: () => {
              showOutline = !showOutline;
              syncOutlineSidebar(view);
            },
          },
          {
            label: t("分页线", "Page Breaks"),
            checked: () => showPageBreaks,
            run: () => togglePageBreaksVisibility(),
          },
          { divider: true },
          { label: "75%", checked: () => currentZoom === 75, run: () => applyZoom(75, view) },
          { label: "90%", checked: () => currentZoom === 90, run: () => applyZoom(90, view) },
          { label: "100%", checked: () => currentZoom === 100, run: () => applyZoom(100, view) },
          { label: "115%", checked: () => currentZoom === 115, run: () => applyZoom(115, view) },
          { label: "125%", checked: () => currentZoom === 125, run: () => applyZoom(125, view) },
          { label: t("全宽", "Fit Width"), checked: () => currentZoom === "fit", run: () => applyZoom("fit", view) },
          { divider: true },
          {
            label: t("深色模式", "Dark Mode"),
            checked: () => currentColorScheme === "dark",
            run: () => applyColorScheme(currentColorScheme === "dark" ? "light" : "dark"),
          },
          { divider: true },
          {
            label: "简体中文",
            checked: () => getLocale() === "zh-CN",
            run: () => setLocale("zh-CN"),
          },
          {
            label: "English",
            checked: () => getLocale() === "en-US",
            run: () => setLocale("en-US"),
          },
          { divider: true },
          ...(availableThemes.length > 0
            ? availableThemes.map((item) => ({
                label: localizeThemeName(item.spec.id, item.spec.name),
                checked: () => currentThemeId === item.spec.id,
                run: () => void applyTheme(item.spec.id, view),
              }))
            : [
                { label: t("学术论文", "Academic Paper"), checked: () => currentThemeId === "academic", run: () => void applyTheme("academic", view) },
                { label: t("标准公文", "Official Document"), checked: () => currentThemeId === "official", run: () => void applyTheme("official", view) },
                { label: t("技术报告", "Technical Report"), checked: () => currentThemeId === "tech_report", run: () => void applyTheme("tech_report", view) },
              ]),
          { divider: true },
          { label: t("管理主题…", "Manage Themes…"), run: () => void openThemeManager(view) },
        ],
      },
    ],
  });
}

function bindGlobalShortcuts(view: EditorView): void {
  window.addEventListener("keydown", (e) => {
    const mod = e.metaKey || e.ctrlKey;
    if (!mod) return;
    const key = e.key.toLowerCase();
    if (key === "n" && !e.shiftKey) {
      e.preventDefault();
      createNewDocument(view);
    } else if (key === "o" && !e.shiftKey) {
      e.preventDefault();
      void importMarkdownFile(view);
    } else if (key === "s" && !e.shiftKey) {
      e.preventDefault();
      if (currentMode === "markdown") {
        void saveMarkdownChanges(view);
      } else {
        void saveProjectFile(view);
      }
    } else if (key === "f" && !e.shiftKey) {
      e.preventDefault();
      findReplaceCtrl?.open(false);
    } else if (key === "h" && !e.shiftKey) {
      e.preventDefault();
      findReplaceCtrl?.open(true);
    } else if (key === "e" && e.shiftKey) {
      e.preventDefault();
      void runExport(view);
    } else if (key === "p" && e.shiftKey) {
      e.preventDefault();
      void runExportPdf(view);
    } else if (key === "p" && !e.shiftKey) {
      e.preventDefault();
      void runNativePrint(view);
    } else if (key === "/" && !e.shiftKey) {
      e.preventDefault();
      void switchEditorMode(currentMode === "wysiwyg" ? "markdown" : "wysiwyg", view);
    } else if (key === "\\" && !e.shiftKey) {
      e.preventDefault();
      showOutline = !showOutline;
      syncOutlineSidebar(view);
    }
  });
}

function handleMarkdownTabIndent(ta: HTMLTextAreaElement, outdent: boolean): void {
  const start = ta.selectionStart;
  const end = ta.selectionEnd;
  const value = ta.value;
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  const selectedBlock = value.slice(lineStart, end);

  if (!outdent && start === end && !selectedBlock.includes("\n")) {
    if (!document.execCommand("insertText", false, "  ")) {
      ta.setRangeText("  ", start, end, "end");
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    }
    return;
  }

  const lines = selectedBlock.split("\n");
  let firstLineDelta = 0;
  const updated = lines
    .map((line, idx) => {
      if (outdent) {
        const stripped = line.startsWith("  ")
          ? line.slice(2)
          : line.startsWith("\t") || line.startsWith(" ")
            ? line.slice(1)
            : line;
        if (idx === 0) firstLineDelta = stripped.length - line.length;
        return stripped;
      }
      if (idx === 0) firstLineDelta = 2;
      return `  ${line}`;
    })
    .join("\n");

  ta.setSelectionRange(lineStart, end);
  if (!document.execCommand("insertText", false, updated)) {
    ta.setRangeText(updated, lineStart, end, "end");
    ta.dispatchEvent(new Event("input", { bubbles: true }));
  }
  const nextStart = Math.max(lineStart, start + firstLineDelta);
  const nextEnd = Math.max(nextStart, lineStart + updated.length);
  ta.setSelectionRange(nextStart, nextEnd);
}

function applyStaticHtmlI18n(): void {
  document.documentElement.lang = getLocale();
  document.title = "LMDoc";

  const restoreBtn = document.getElementById("draft-restore-btn");
  if (restoreBtn) restoreBtn.textContent = t("恢复", "Restore");
  const dismissBtn = document.getElementById("draft-dismiss-btn");
  if (dismissBtn) dismissBtn.textContent = t("忽略", "Dismiss");

  const mdBannerSpan = document.querySelector<HTMLElement>(".lmdoc-md-editor-banner > span");
  if (mdBannerSpan) {
    mdBannerSpan.textContent = t("Markdown 源码", "Markdown Source");
  }
  const mdBackBtn = document.getElementById("md-back-btn");
  if (mdBackBtn) mdBackBtn.textContent = t("返回精排", "WYSIWYG");

  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  if (mdEl) {
    mdEl.placeholder = t("输入或粘贴 Markdown…", "Write or paste Markdown…");
  }

  const modalCopyBtn = document.getElementById("lmdoc-modal-copy");
  if (modalCopyBtn) modalCopyBtn.textContent = t("复制", "Copy");
  const modalCloseBtn = document.getElementById("lmdoc-modal-close");
  if (modalCloseBtn) modalCloseBtn.textContent = t("关闭", "Close");
}

function mountAllChrome(view: EditorView): void {
  const menubarEl = document.getElementById("menubar");
  const toolbarEl = document.getElementById("toolbar");
  const mdToolbarEl = document.getElementById("md-toolbar");
  const mdTextarea = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  const outlineEl = document.getElementById("outline-panel");

  if (menubarEl) {
    menubarCtrl = setupMenubar(menubarEl, view);
    menubarCtrl.setMode(currentMode);
    menubarCtrl.setZoomLabel(currentZoom);
    menubarCtrl.setOutlineOpen(showOutline);
    menubarCtrl.setColorScheme(currentColorScheme);
  }
  if (toolbarEl) {
    mountWordToolbar(toolbarEl, view, {
      onNewDocument: () => createNewDocument(view),
      onImportMarkdown: () => importMarkdownFile(view),
      onPasteClean: () => void pasteFromClipboardAndClean(view),
      onAlignFromMarkdown: () => void alignWysiwygWithMarkdown(view),
      onExportDocx: () => void runExport(view),
      onExportPdf: () => void runExportPdf(view),
      onInsertImage: () => insertLocalImage(view),
      onFindReplace: () => findReplaceCtrl?.open(true),
      onThemeChange: (id) => void applyTheme(id, view),
      onOpenThemeManager: () => void openThemeManager(view),
      onTypographyChange: (patch) => applyTypographyOverrides(patch, view),
      initialThemeId: currentThemeId,
    });
    if (availableThemes.length > 0) {
      updateToolbarThemes(
        availableThemes.map((item) => ({ id: item.spec.id, name: item.spec.name })),
        currentThemeId
      );
    }
    syncWordTypographyControls((currentThemeBundle.spec.body.first_line_indent_chars ?? 0) > 0);
  }
  if (mdToolbarEl && mdTextarea) {
    mountMarkdownToolbar(mdToolbarEl, mdTextarea, {
      onNewDocument: () => createNewDocument(view),
      onImportMarkdown: () => void importMarkdownFile(view),
      onSaveMarkdown: () => void saveMarkdownChanges(view),
      onPasteClean: () => void pasteFromClipboardAndClean(view),
      onExportDocx: () => void runExport(view),
      onExportPdf: () => void runExportPdf(view),
      onInsertRemoteImage: () => insertRemoteImage(view),
      onFindReplace: () => findReplaceCtrl?.open(true),
    });
  }
  if (outlineEl) mountOutlinePanel(outlineEl, view);
  applyStaticHtmlI18n();
  syncDocTitle(view);
  updateStatusBar(view);
}

function bindChromeControls(view: EditorView): void {
  const mdBackBtn = document.getElementById("md-back-btn");
  if (mdBackBtn) mdBackBtn.onclick = () => void switchEditorMode("wysiwyg", view);

  const mdEl = document.getElementById("md-editor") as HTMLTextAreaElement | null;
  if (mdEl) {
    mdEl.addEventListener("input", () => {
      isDirty = true;
      if (currentMarkdownPath) currentMarkdownSource = mdEl.value;
      scheduleMarkdownAutosave(mdEl.value);
      if (mdStatusTimer !== null) window.clearTimeout(mdStatusTimer);
      mdStatusTimer = window.setTimeout(() => {
        mdStatusTimer = null;
        menubarCtrl?.setDocTitle(deriveDocTitle(view), true);
        updateStatusBar(view);
      }, 120);
    });
    mdEl.addEventListener("keydown", (e) => {
      if (e.key === "Tab") {
        e.preventDefault();
        handleMarkdownTabIndent(mdEl, e.shiftKey);
        return;
      }
      const mod = e.metaKey || e.ctrlKey;
      if (!mod || e.shiftKey || e.altKey) return;
      const key = e.key.toLowerCase();
      if (key === "b") {
        e.preventDefault();
        wrapMarkdownSelection(mdEl, "**", "**", t("加粗文本", "bold text"));
      } else if (key === "i") {
        e.preventDefault();
        wrapMarkdownSelection(mdEl, "*", "*", t("斜体文本", "italic text"));
      } else if (key === "k") {
        e.preventDefault();
        wrapMarkdownSelection(mdEl, "[", "](https://)", t("链接文字", "link text"));
      }
    });
  }

  const backdrop = document.getElementById("lmdoc-modal-backdrop");
  const closeBtn = document.getElementById("lmdoc-modal-close");
  const copyBtn = document.getElementById("lmdoc-modal-copy");
  const closeModal = () => {
    if (backdrop) backdrop.style.display = "none";
  };
  if (closeBtn) closeBtn.onclick = closeModal;
  if (backdrop) {
    backdrop.onclick = (e) => {
      if (e.target === backdrop) closeModal();
    };
  }
  if (copyBtn) {
    copyBtn.onclick = () => {
      if (lastRawPaste && navigator.clipboard?.writeText) {
        void navigator.clipboard
          .writeText(lastRawPaste)
          .then(() => showToast(t("已复制原始文本", "Copied raw text")));
      }
    };
  }
}

function showBootError(err: unknown): void {
  const msg = err instanceof Error ? `${err.message}\n${err.stack ?? ""}` : String(err);
  const statusEl = document.getElementById("lmdoc-status");
  if (statusEl) {
    statusEl.textContent = t(
      `初始化失败：${err instanceof Error ? err.message : String(err)}`,
      `Init failed: ${err instanceof Error ? err.message : String(err)}`
    );
  }
  const editorEl = document.getElementById("editor");
  if (editorEl && editorEl.childElementCount === 0) {
    editorEl.innerHTML = `<pre style="padding:24px;color:#b91c1c;white-space:pre-wrap;font-size:13px;">LMDoc init error:\n${msg.replace(/</g, "&lt;")}</pre>`;
  }
}

function boot(): void {
  try {
    const isMac = /mac/i.test(navigator.platform || navigator.userAgent);
    document.documentElement.dataset.platform = isMac ? "macos" : "windows";

    const view = mountEditor();

    findReplaceCtrl = mountFindReplace(
      view,
      () => currentMode,
      () => document.getElementById("md-editor") as HTMLTextAreaElement | null
    );

    initColorScheme();
    mountAllChrome(view);
    bindChromeControls(view);
    syncOutlineSidebar();
    bindGlobalShortcuts(view);
    applyZoom(currentZoom, view);

    onLocaleChange(() => {
      mountAllChrome(view);
      const printableMm = Math.max(
        60,
        currentThemeBundle.spec.paper.height_mm -
          currentThemeBundle.spec.paper.margin_top_mm -
          currentThemeBundle.spec.paper.margin_bottom_mm
      );
      refreshPagination(view, {
        pageContentHeightPx: Math.round(printableMm * MM_TO_PX),
        headerText: currentThemeBundle.spec.header_footer.show_header
          ? currentThemeBundle.spec.header_footer.header_text
          : "",
      });
    });

    const canvasEl = document.getElementById("canvas");
    if (canvasEl) {
      let lastCanvasWidth = canvasEl.clientWidth;
      const canvasResizeObserver = new ResizeObserver(() => {
        const nextWidth = canvasEl.clientWidth;
        if (Math.abs(nextWidth - lastCanvasWidth) < 1) return;
        lastCanvasWidth = nextWidth;
        if (currentZoom === "fit" && currentMode === "wysiwyg") {
          applyZoom("fit", view);
        }
      });
      canvasResizeObserver.observe(canvasEl);
    }
    // Zero-IPC first paint: apply built-in academic CSS synchronously before revealing the window
    let styleEl = document.getElementById("lmdoc-theme-vars");
    if (!styleEl) {
      styleEl = document.createElement("style");
      styleEl.id = "lmdoc-theme-vars";
      document.head.appendChild(styleEl);
    }
    styleEl.textContent = DEFAULT_THEME_BUNDLE.css;

    // On macOS, a hidden NSWindow is occluded so WKWebView throttles/suspends
    // requestAnimationFrame(). Invoke show_main_window directly after DOM commit.
    const revealWindow = () => {
      void invoke("show_main_window").catch(() => {});
    };

    // Register OS file-open listener and consume any preloaded launch-time file
    // concurrently so startup avoids serial IPC roundtrips before showing the window.
    void (async () => {
      let openedExternal = false;
      let pendingEventOpen: Promise<void> | null = null;
      const listenPromise = listen<OpenTextResponse>("lmdoc://open-file", (event) => {
        openedExternal = true;
        pendingEventOpen = applyIncomingOpenFile(view, event.payload);
      }).catch(() => {});
      const pendingPromise = invoke<OpenTextResponse | null>("take_pending_open_file").catch((err) => {
        showToast(t(`打开启动文件失败：${String(err)}`, `Failed to open file: ${String(err)}`), 5000);
        return null;
      });
      const [, pending] = await Promise.all([listenPromise, pendingPromise]);
      if (pending && !pending.cancelled && pending.content != null && pending.filename) {
        openedExternal = true;
        await applyIncomingOpenFile(view, pending);
      }
      if (pendingEventOpen) {
        await pendingEventOpen;
      }
      if (!openedExternal) {
        currentDocName = t("未命名文档", "Untitled Document");
        currentMeta = { title: currentDocName, theme_id: currentThemeId };
        isDirty = false;
        syncDocTitle(view);
        updateStatusBar(view);
        checkDraftRecovery(view);
      }
      revealWindow();
      if (!openedExternal && currentMode === "wysiwyg") {
        view.focus();
      }
    })();

    // Sync custom themes asynchronously after first paint without blocking startup
    window.setTimeout(() => {
      void refreshThemeCatalog().then((list) => {
        const active = list.find((item) => item.spec.id === currentThemeId);
        if (active?.is_customized) {
          void applyTheme(currentThemeId, view);
        }
      });
    }, 0);
  } catch (err) {
    console.error("LMDoc boot failed:", err);
    showBootError(err);
    void invoke("show_main_window").catch(() => {});
  }
}

if (document.readyState === "loading") {
  window.addEventListener("DOMContentLoaded", boot, { once: true });
} else {
  boot();
}
