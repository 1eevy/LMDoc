import { localizeThemeName, t } from "../i18n";

export type NumberingFormat = "none" | "decimal" | "chinese_section";

export interface ThemeSpec {
  id: string;
  name: string;
  description: string;
  paper: {
    name: string;
    width_mm: number;
    height_mm: number;
    margin_top_mm: number;
    margin_bottom_mm: number;
    margin_left_mm: number;
    margin_right_mm: number;
  };
  fonts: {
    body_latin: string;
    body_cjk: string;
    heading_latin: string;
    heading_cjk: string;
    mono_latin: string;
    mono_cjk: string;
    math_font: string;
  };
  body: {
    font_size_pt: number;
    line_height_multiple: number;
    first_line_indent_chars: number;
    space_after_pt: number;
    text_color_hex: string;
    justify: boolean;
  };
  headings: {
    level: number;
    font_size_pt: number;
    bold: boolean;
    space_before_pt: number;
    space_after_pt: number;
    color_hex: string;
    numbering_format: NumberingFormat;
  }[];
  table: {
    three_line_table: boolean;
    header_fill_hex: string | null;
    border_color_hex: string;
    outer_border_pt: number;
    inner_border_pt: number;
    font_size_pt: number;
    repeat_header: boolean;
    prevent_row_split: boolean;
  };
  code: {
    font_size_pt: number;
    background_hex: string;
    border_hex: string;
    inline_code_box?: boolean;
  };
  header_footer: {
    show_header: boolean;
    header_text: string;
    show_page_numbers: boolean;
  };
}

export interface ThemeListItem {
  spec: ThemeSpec;
  is_builtin: boolean;
  is_customized: boolean;
}

export interface ThemeManagerOptions {
  themes: ThemeListItem[];
  activeThemeId: string;
  onSave: (spec: ThemeSpec) => Promise<ThemeListItem[]>;
  onDeleteOrReset: (themeId: string) => Promise<{ themes: ThemeListItem[]; nextActiveId: string }>;
}

const CJK_FONT_PRESETS = ["SimSun", "FangSong", "SimHei", "KaiTi", "Microsoft YaHei", "Songti SC", "PingFang SC"];
const LATIN_FONT_PRESETS = ["Times New Roman", "Calibri", "Georgia", "Arial", "Helvetica Neue"];
const MONO_FONT_PRESETS = ["Consolas", "JetBrains Mono", "Courier New", "Menlo", "SF Mono"];

function cloneSpec(spec: ThemeSpec): ThemeSpec {
  return JSON.parse(JSON.stringify(spec)) as ThemeSpec;
}

function toCssHex(hex: string, fallback = "#1A1A1A"): string {
  const clean = (hex || "").trim().replace(/^#/, "");
  return /^[0-9a-fA-F]{6}$/.test(clean) ? `#${clean.toUpperCase()}` : fallback;
}

function stripHash(hex: string): string {
  return hex.trim().replace(/^#/, "").toUpperCase();
}

function numVal(input: HTMLInputElement, fallback: number): number {
  const n = Number(input.value);
  return Number.isFinite(n) ? n : fallback;
}

function makeDatalist(id: string, values: string[]): HTMLDataListElement {
  const dl = document.createElement("datalist");
  dl.id = id;
  for (const v of values) {
    const opt = document.createElement("option");
    opt.value = v;
    dl.appendChild(opt);
  }
  return dl;
}

/**
 * Opens a minimalist two-pane Theme Management modal allowing users to
 * edit built-in themes, reset them to factory defaults, or create/duplicate/delete custom themes.
 */
export function openThemeManagerModal(opts: ThemeManagerOptions): void {
  const existing = document.getElementById("lmdoc-theme-modal-backdrop");
  existing?.remove();

  let themes: ThemeListItem[] = opts.themes.map((item) => ({
    spec: cloneSpec(item.spec),
    is_builtin: item.is_builtin,
    is_customized: item.is_customized,
  }));
  let selectedId = opts.activeThemeId;
  if (!themes.some((item) => item.spec.id === selectedId) && themes.length > 0) {
    selectedId = themes[0].spec.id;
  }
  let draft: ThemeSpec = cloneSpec(
    (themes.find((item) => item.spec.id === selectedId) ?? themes[0]).spec
  );
  let busy = false;

  const backdrop = document.createElement("div");
  backdrop.id = "lmdoc-theme-modal-backdrop";
  backdrop.className = "lmdoc-modal-backdrop";

  const modal = document.createElement("div");
  modal.className = "lmdoc-modal lmdoc-theme-modal";
  modal.setAttribute("role", "dialog");
  modal.setAttribute("aria-modal", "true");

  // Header
  const header = document.createElement("div");
  header.className = "lmdoc-modal-header";
  const titleEl = document.createElement("span");
  titleEl.textContent = t("主题管理", "Theme Manager");
  const closeTopBtn = document.createElement("button");
  closeTopBtn.type = "button";
  closeTopBtn.className = "lmdoc-btn lmdoc-btn-xs";
  closeTopBtn.textContent = t("关闭", "Close");
  header.append(titleEl, closeTopBtn);

  // Body (2 panes)
  const body = document.createElement("div");
  body.className = "lmdoc-theme-modal-body";

  const sidebar = document.createElement("div");
  sidebar.className = "lmdoc-theme-sidebar";

  const listWrap = document.createElement("div");
  listWrap.className = "lmdoc-theme-list";

  const newBtn = document.createElement("button");
  newBtn.type = "button";
  newBtn.className = "lmdoc-btn lmdoc-btn-xs lmdoc-theme-new-btn";
  newBtn.textContent = t("+ 新建主题", "+ New Theme");

  sidebar.append(listWrap, newBtn);

  const formWrap = document.createElement("div");
  formWrap.className = "lmdoc-theme-form";

  const cjkList = makeDatalist("lmdoc-dl-cjk-fonts", CJK_FONT_PRESETS);
  const latinList = makeDatalist("lmdoc-dl-latin-fonts", LATIN_FONT_PRESETS);
  const monoList = makeDatalist("lmdoc-dl-mono-fonts", MONO_FONT_PRESETS);
  body.append(sidebar, formWrap, cjkList, latinList, monoList);

  // Footer
  const footer = document.createElement("div");
  footer.className = "lmdoc-modal-footer lmdoc-theme-modal-footer";

  const footerLeft = document.createElement("div");
  footerLeft.className = "lmdoc-theme-footer-group";
  const duplicateBtn = document.createElement("button");
  duplicateBtn.type = "button";
  duplicateBtn.className = "lmdoc-btn lmdoc-btn-xs";
  duplicateBtn.textContent = t("复制为新主题", "Duplicate");

  const dangerBtn = document.createElement("button");
  dangerBtn.type = "button";
  dangerBtn.className = "lmdoc-btn lmdoc-btn-xs lmdoc-theme-danger-btn";
  footerLeft.append(duplicateBtn, dangerBtn);

  const footerRight = document.createElement("div");
  footerRight.className = "lmdoc-theme-footer-group";
  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "lmdoc-btn lmdoc-btn-xs";
  cancelBtn.textContent = t("取消", "Cancel");

  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.className = "lmdoc-btn lmdoc-btn-xs lmdoc-btn-primary";
  saveBtn.textContent = t("保存并应用", "Save & Apply");
  footerRight.append(cancelBtn, saveBtn);

  footer.append(footerLeft, footerRight);
  modal.append(header, body, footer);
  backdrop.appendChild(modal);

  const makeField = (label: string, control: HTMLElement, span2 = false): HTMLElement => {
    const f = document.createElement("label");
    f.className = span2 ? "lmdoc-tf-field is-span2" : "lmdoc-tf-field";
    const lbl = document.createElement("span");
    lbl.className = "lmdoc-tf-label";
    lbl.textContent = label;
    f.append(lbl, control);
    return f;
  };

  const makeTextInput = (value: string, placeholder = "", listId?: string): HTMLInputElement => {
    const inp = document.createElement("input");
    inp.type = "text";
    inp.className = "lmdoc-tf-input";
    inp.value = value;
    inp.placeholder = placeholder;
    if (listId) inp.setAttribute("list", listId);
    return inp;
  };

  const makeNumInput = (value: number, step: string, min: number, max: number): HTMLInputElement => {
    const inp = document.createElement("input");
    inp.type = "number";
    inp.className = "lmdoc-tf-input";
    inp.value = String(value);
    inp.step = step;
    inp.min = String(min);
    inp.max = String(max);
    return inp;
  };

  const makeColorInput = (hex: string): HTMLInputElement => {
    const inp = document.createElement("input");
    inp.type = "color";
    inp.className = "lmdoc-tf-color";
    inp.value = toCssHex(hex);
    return inp;
  };

  const makeCheck = (label: string, checked: boolean): { wrap: HTMLLabelElement; input: HTMLInputElement } => {
    const wrap = document.createElement("label");
    wrap.className = "lmdoc-tf-check";
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = checked;
    const span = document.createElement("span");
    span.textContent = label;
    wrap.append(input, span);
    return { wrap, input };
  };

  let readDraftFromForm: () => ThemeSpec = () => draft;

  const renderSidebar = () => {
    listWrap.innerHTML = "";
    for (const item of themes) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `lmdoc-theme-list-item${item.spec.id === selectedId ? " is-selected" : ""}`;

      const nameSpan = document.createElement("span");
      nameSpan.className = "lmdoc-theme-list-name";
      nameSpan.textContent = localizeThemeName(item.spec.id, item.spec.name);
      btn.appendChild(nameSpan);

      if (!item.is_builtin) {
        const badge = document.createElement("span");
        badge.className = "lmdoc-theme-badge";
        badge.textContent = t("自定义", "Custom");
        btn.appendChild(badge);
      } else if (item.is_customized) {
        const badge = document.createElement("span");
        badge.className = "lmdoc-theme-badge is-modified";
        badge.textContent = t("已改", "Edited");
        btn.appendChild(badge);
      }

      btn.onclick = () => {
        selectedId = item.spec.id;
        draft = cloneSpec(item.spec);
        renderSidebar();
        renderForm();
      };
      listWrap.appendChild(btn);
    }
  };

  const renderForm = () => {
    formWrap.innerHTML = "";
    const metaItem = themes.find((item) => item.spec.id === selectedId);
    const isBuiltin = metaItem ? metaItem.is_builtin : false;
    const isCustomized = metaItem ? metaItem.is_customized : false;

    if (!isBuiltin) {
      dangerBtn.style.display = "inline-flex";
      dangerBtn.textContent = t("删除主题", "Delete Theme");
    } else if (isCustomized) {
      dangerBtn.style.display = "inline-flex";
      dangerBtn.textContent = t("恢复默认", "Reset Default");
    } else {
      dangerBtn.style.display = "none";
    }

    const addSection = (title: string): HTMLDivElement => {
      const sec = document.createElement("div");
      sec.className = "lmdoc-tf-section";
      const h = document.createElement("div");
      h.className = "lmdoc-tf-section-title";
      h.textContent = title;
      const grid = document.createElement("div");
      grid.className = "lmdoc-tf-grid";
      sec.append(h, grid);
      formWrap.appendChild(sec);
      return grid;
    };

    // 1. Basic info
    const secBasic = addSection(t("基本信息", "General"));
    const nameInp = makeTextInput(draft.name, t("例如：学位论文 / 汇报模板", "e.g., Thesis / Report Template"));
    const descInp = makeTextInput(draft.description, t("简短描述排版风格", "Brief style description"));
    secBasic.append(makeField(t("主题名称", "Theme Name"), nameInp), makeField(t("说明", "Description"), descInp));

    // 2. Margins
    const secPaper = addSection(t("A4 页边距 (mm)", "A4 Margins (mm)"));
    const mTop = makeNumInput(draft.paper.margin_top_mm, "0.5", 5, 80);
    const mBottom = makeNumInput(draft.paper.margin_bottom_mm, "0.5", 5, 80);
    const mLeft = makeNumInput(draft.paper.margin_left_mm, "0.5", 5, 80);
    const mRight = makeNumInput(draft.paper.margin_right_mm, "0.5", 5, 80);
    secPaper.classList.add("is-cols-4");
    secPaper.append(
      makeField(t("上边距", "Top"), mTop),
      makeField(t("下边距", "Bottom"), mBottom),
      makeField(t("左边距", "Left"), mLeft),
      makeField(t("右边距", "Right"), mRight)
    );

    // 3. Fonts
    const secFonts = addSection(t("中英字体", "Fonts"));
    const bodyCjk = makeTextInput(draft.fonts.body_cjk, "SimSun", "lmdoc-dl-cjk-fonts");
    const bodyLatin = makeTextInput(draft.fonts.body_latin, "Times New Roman", "lmdoc-dl-latin-fonts");
    const headCjk = makeTextInput(draft.fonts.heading_cjk, "SimHei", "lmdoc-dl-cjk-fonts");
    const monoLatin = makeTextInput(draft.fonts.mono_latin, "Consolas", "lmdoc-dl-mono-fonts");
    secFonts.append(
      makeField(t("正文中文字体", "Body CJK Font"), bodyCjk),
      makeField(t("正文英文字体", "Body Latin Font"), bodyLatin),
      makeField(t("标题中文字体", "Heading CJK Font"), headCjk),
      makeField(t("代码等宽字体", "Monospace Font"), monoLatin)
    );

    // 4. Body typography
    const secBody = addSection(t("正文排版", "Body Typography"));
    secBody.classList.add("is-cols-4");
    const bodySize = makeNumInput(draft.body.font_size_pt, "0.5", 6, 48);
    const lineHeight = makeNumInput(draft.body.line_height_multiple, "0.05", 0.8, 3.5);
    const indentChars = makeNumInput(draft.body.first_line_indent_chars, "0.5", 0, 8);
    const spaceAfter = makeNumInput(draft.body.space_after_pt, "0.5", 0, 72);
    const bodyColor = makeColorInput(draft.body.text_color_hex);
    const justifyChk = makeCheck(t("两端对齐", "Justify"), draft.body.justify);
    secBody.append(
      makeField(t("字号 (pt)", "Size (pt)"), bodySize),
      makeField(t("行距倍数", "Line Height"), lineHeight),
      makeField(t("首行缩进 (字)", "First Indent (ch)"), indentChars),
      makeField(t("段后距 (pt)", "Space After (pt)"), spaceAfter),
      makeField(t("正文颜色", "Text Color"), bodyColor),
      justifyChk.wrap
    );

    // 5. Headings & Table / Header-Footer
    const secHead = addSection(t("标题、表格与页眉", "Headings, Tables & Header"));
    secHead.classList.add("is-cols-4");
    const h1Size = makeNumInput(draft.headings[0]?.font_size_pt ?? 15, "0.5", 8, 72);
    const h2Size = makeNumInput(draft.headings[1]?.font_size_pt ?? 14, "0.5", 8, 72);
    const h3Size = makeNumInput(draft.headings[2]?.font_size_pt ?? 12, "0.5", 8, 72);
    const h4Size = makeNumInput(draft.headings[3]?.font_size_pt ?? 10.5, "0.5", 8, 72);

    const numSelect = document.createElement("select");
    numSelect.className = "lmdoc-tf-input";
    const numOpts: [NumberingFormat, string][] = [
      ["none", t("不自动编号", "None")],
      ["decimal", t("多级数字 (1.1)", "Decimal (1.1)")],
      ["chinese_section", t("公文序号 (一、)", "Chinese (一、)")],
    ];
    const currentNum = draft.headings[0]?.numbering_format ?? "none";
    for (const [val, lbl] of numOpts) {
      const o = document.createElement("option");
      o.value = val;
      o.textContent = lbl;
      if (val === currentNum) o.selected = true;
      numSelect.appendChild(o);
    }

    const headColor = makeColorInput(draft.headings[0]?.color_hex ?? "111111");
    const headBoldChk = makeCheck(t("标题加粗", "Bold Headings"), draft.headings[0]?.bold ?? true);
    const threeLineChk = makeCheck(t("学术三线表", "Three-Line Table"), draft.table.three_line_table);
    const inlineCodeBoxChk = makeCheck(t("行内代码灰底", "Inline Code Box"), draft.code?.inline_code_box ?? false);
    const tableSize = makeNumInput(draft.table.font_size_pt, "0.5", 6, 36);
    const headerText = makeTextInput(draft.header_footer.header_text, t("留空则不显示页眉文字", "Leave blank to hide header"));
    const pageNumChk = makeCheck(t("显示页码", "Page Numbers"), draft.header_footer.show_page_numbers);

    secHead.append(
      makeField(t("H1 字号", "H1 Size"), h1Size),
      makeField(t("H2 字号", "H2 Size"), h2Size),
      makeField(t("H3 字号", "H3 Size"), h3Size),
      makeField(t("H4 字号", "H4 Size"), h4Size),
      makeField(t("标题编号", "Numbering"), numSelect),
      makeField(t("标题颜色", "Heading Color"), headColor),
      makeField(t("表格字号", "Table Size"), tableSize),
      makeField(t("页眉文字", "Header Text"), headerText),
      headBoldChk.wrap,
      threeLineChk.wrap,
      inlineCodeBoxChk.wrap,
      pageNumChk.wrap
    );

    readDraftFromForm = (): ThemeSpec => {
      const next = cloneSpec(draft);
      next.name = nameInp.value.trim() || next.name || t("自定义主题", "Custom Theme");
      next.description = descInp.value.trim();
      next.paper.margin_top_mm = numVal(mTop, next.paper.margin_top_mm);
      next.paper.margin_bottom_mm = numVal(mBottom, next.paper.margin_bottom_mm);
      next.paper.margin_left_mm = numVal(mLeft, next.paper.margin_left_mm);
      next.paper.margin_right_mm = numVal(mRight, next.paper.margin_right_mm);

      next.fonts.body_cjk = bodyCjk.value.trim() || next.fonts.body_cjk;
      next.fonts.body_latin = bodyLatin.value.trim() || next.fonts.body_latin;
      next.fonts.heading_cjk = headCjk.value.trim() || next.fonts.heading_cjk;
      next.fonts.heading_latin = bodyLatin.value.trim() || next.fonts.heading_latin;
      next.fonts.mono_latin = monoLatin.value.trim() || next.fonts.mono_latin;
      next.fonts.mono_cjk = bodyCjk.value.trim() || next.fonts.mono_cjk;

      next.body.font_size_pt = numVal(bodySize, next.body.font_size_pt);
      next.body.line_height_multiple = numVal(lineHeight, next.body.line_height_multiple);
      next.body.first_line_indent_chars = numVal(indentChars, next.body.first_line_indent_chars);
      next.body.space_after_pt = numVal(spaceAfter, next.body.space_after_pt);
      next.body.text_color_hex = stripHash(bodyColor.value);
      next.body.justify = justifyChk.input.checked;

      const hSizes = [
        numVal(h1Size, next.headings[0]?.font_size_pt ?? 15),
        numVal(h2Size, next.headings[1]?.font_size_pt ?? 14),
        numVal(h3Size, next.headings[2]?.font_size_pt ?? 12),
        numVal(h4Size, next.headings[3]?.font_size_pt ?? 10.5),
      ];
      const numbering = numSelect.value as NumberingFormat;
      const hColor = stripHash(headColor.value);
      const hBold = headBoldChk.input.checked;
      next.headings = next.headings.map((h, i) => ({
        ...h,
        level: i + 1,
        font_size_pt: hSizes[i] ?? h.font_size_pt,
        bold: hBold,
        color_hex: hColor,
        numbering_format: numbering,
      }));

      next.table.three_line_table = threeLineChk.input.checked;
      next.table.font_size_pt = numVal(tableSize, next.table.font_size_pt);
      next.code.inline_code_box = inlineCodeBoxChk.input.checked;
      next.header_footer.header_text = headerText.value.trim();
      next.header_footer.show_header = next.header_footer.header_text.length > 0;
      next.header_footer.show_page_numbers = pageNumChk.input.checked;
      return next;
    };
  };

  const createCustomFrom = (base: ThemeSpec, nameSuffix: string) => {
    const newId = `custom_${Date.now().toString(36)}`;
    const copy = cloneSpec(base);
    copy.id = newId;
    const baseDisplay = localizeThemeName(base.id, base.name).replace(/（.*?）/g, "").trim();
    copy.name = `${baseDisplay || t("自定义主题", "Custom Theme")} ${nameSuffix}`.trim();
    themes.push({ spec: copy, is_builtin: false, is_customized: false });
    selectedId = newId;
    draft = cloneSpec(copy);
    renderSidebar();
    renderForm();
  };

  newBtn.onclick = () => {
    const base = (themes.find((item) => item.spec.id === selectedId) ?? themes[0]).spec;
    createCustomFrom(base, t("自定义", "Custom"));
  };

  duplicateBtn.onclick = () => {
    const currentDraft = readDraftFromForm();
    createCustomFrom(currentDraft, t("副本", "Copy"));
  };

  const closeModal = () => {
    document.removeEventListener("keydown", onKeyDown);
    backdrop.remove();
  };

  const handleSave = async () => {
    if (busy) return;
    busy = true;
    saveBtn.disabled = true;
    try {
      const specToSave = readDraftFromForm();
      themes = await opts.onSave(specToSave);
      selectedId = specToSave.id;
      closeModal();
    } finally {
      busy = false;
      saveBtn.disabled = false;
    }
  };

  dangerBtn.onclick = async () => {
    if (busy) return;
    busy = true;
    dangerBtn.disabled = true;
    try {
      const result = await opts.onDeleteOrReset(selectedId);
      themes = result.themes;
      selectedId = result.nextActiveId;
      const nextItem = themes.find((item) => item.spec.id === selectedId) ?? themes[0];
      if (nextItem) {
        selectedId = nextItem.spec.id;
        draft = cloneSpec(nextItem.spec);
      }
      renderSidebar();
      renderForm();
    } finally {
      busy = false;
      dangerBtn.disabled = false;
    }
  };

  saveBtn.onclick = () => void handleSave();
  cancelBtn.onclick = closeModal;
  closeTopBtn.onclick = closeModal;
  backdrop.onclick = (e) => {
    if (e.target === backdrop) closeModal();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      closeModal();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void handleSave();
    }
  };
  document.addEventListener("keydown", onKeyDown);

  renderSidebar();
  renderForm();
  document.body.appendChild(backdrop);
}
