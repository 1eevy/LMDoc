import katex from "katex";
import type { Node as PMNode } from "prosemirror-model";
import type { EditorView, NodeView } from "prosemirror-view";
import { t } from "../i18n";

const MAX_KATEX_HTML_CACHE = 512;
const katexHtmlCache = new Map<string, string>();

function renderLatexToCachedHtml(rawLatex: string, displayMode: boolean): string | null {
  const key = `${displayMode ? "D" : "I"}:${rawLatex}`;
  const cached = katexHtmlCache.get(key);
  if (cached !== undefined) {
    // Refresh LRU recency
    katexHtmlCache.delete(key);
    katexHtmlCache.set(key, cached);
    return cached;
  }
  const latex = sanitizeMathForKatex(rawLatex);
  try {
    const html = katex.renderToString(latex || "\\square", getKatexRenderOptions(displayMode));
    if (katexHtmlCache.size >= MAX_KATEX_HTML_CACHE) {
      const oldestKey = katexHtmlCache.keys().next().value;
      if (oldestKey !== undefined) katexHtmlCache.delete(oldestKey);
    }
    katexHtmlCache.set(key, html);
    return html;
  } catch {
    return null;
  }
}

/**
 * Interactive KaTeX NodeView for both `math_inline` and `math_block`.
 *
 * Double-clicking (or clicking when selected) opens an inline floating LaTeX
 * editor popover with live KaTeX preview, committing edits via a single ProseMirror transaction.
 */
export class MathNodeView implements NodeView {
  dom: HTMLElement;
  private node: PMNode;
  private view: EditorView;
  private getPos: () => number | undefined;
  private isDisplay: boolean;

  constructor(node: PMNode, view: EditorView, getPos: () => number | undefined) {
    this.node = node;
    this.view = view;
    this.getPos = getPos;
    this.isDisplay = node.type.name === "math_block";

    this.dom = document.createElement(this.isDisplay ? "div" : "span");
    this.dom.className = this.isDisplay
      ? "lmdoc-math-block lmdoc-math-interactive"
      : "lmdoc-math-inline lmdoc-math-interactive";
    this.dom.title = t("双击精修 LaTeX 公式", "Double-click to edit LaTeX formula");
    this.dom.addEventListener("dblclick", (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.openEditorModal();
    });

    this.renderMath();
  }

  private renderMath(): void {
    const raw = String(this.node.attrs.latex ?? "");
    const html = renderLatexToCachedHtml(raw, this.isDisplay);
    if (html !== null) {
      this.dom.innerHTML = html;
    } else {
      this.dom.textContent = sanitizeMathForKatex(raw);
    }
  }

  private openEditorModal(): void {
    openMathPopover({
      owner: this,
      anchor: this.dom,
      initialLatex: String(this.node.attrs.latex ?? ""),
      displayMode: this.isDisplay,
      onCommit: (nextLatex) => {
        const pos = this.getPos();
        if (pos === undefined) return;
        const tr = this.view.state.tr.setNodeMarkup(pos, undefined, {
          ...this.node.attrs,
          latex: nextLatex.trim(),
        });
        this.view.dispatch(tr);
        this.view.focus();
      },
    });
  }

  update(node: PMNode): boolean {
    if (node.type !== this.node.type) return false;
    const unchanged = node.attrs.latex === this.node.attrs.latex;
    this.node = node;
    if (!unchanged) {
      this.renderMath();
    }
    return true;
  }

  destroy(): void {
    if (activePopoverOwner === this) {
      closeActivePopover();
    }
  }

  stopEvent(event: Event): boolean {
    return event.type === "dblclick";
  }

  ignoreMutation(): boolean {
    return true;
  }
}

interface MathPopoverOpts {
  owner: MathNodeView;
  anchor: HTMLElement;
  initialLatex: string;
  displayMode: boolean;
  onCommit: (latex: string) => void;
}

let activePopover: HTMLElement | null = null;
let activePopoverOwner: MathNodeView | null = null;
let activeOutsidePointerDown: ((e: PointerEvent) => void) | null = null;

function closeActivePopover(): void {
  if (activeOutsidePointerDown) {
    document.removeEventListener("pointerdown", activeOutsidePointerDown, true);
    activeOutsidePointerDown = null;
  }
  activePopover?.remove();
  activePopover = null;
  activePopoverOwner = null;
}

function openMathPopover(opts: MathPopoverOpts): void {
  closeActivePopover();

  const popover = document.createElement("div");
  popover.className = "lmdoc-math-popover";

  const header = document.createElement("div");
  header.className = "lmdoc-math-popover-header";
  header.innerHTML = `<span>${
    opts.displayMode
      ? t("块级公式精修 (OMML 同步)", "Display Formula Editor (OMML Sync)")
      : t("行内公式精修", "Inline Formula Editor")
  }</span>`;

  const snippetsBar = document.createElement("div");
  snippetsBar.className = "lmdoc-math-popover-snippets";
  const quickSnippets: [string, string][] = [
    [t("分式", "Frac"), String.raw`\frac{a}{b}`],
    [t("上下标", "Sub/Sup"), "x_{i}^{2}"],
    [t("求和", "Sum"), String.raw`\sum_{i=1}^{n}`],
    [t("积分", "Int"), String.raw`\int_{a}^{b}`],
    [t("根号", "Sqrt"), String.raw`\sqrt{x}`],
    [t("矩阵", "Matrix"), String.raw`\begin{pmatrix} a & b \\ c & d \end{pmatrix}`],
    [t("文本", "Text"), String.raw`\text{note}`],
  ];

  const preview = document.createElement("div");
  preview.className = "lmdoc-math-popover-preview";

  const textarea = document.createElement("textarea");
  textarea.className = "lmdoc-math-popover-input";
  textarea.value = opts.initialLatex;
  textarea.rows = opts.displayMode ? 4 : 2;
  textarea.placeholder = t("输入 LaTeX 源码，例如 \\frac{1}{2} m v^2", "Enter LaTeX source, e.g. \\frac{1}{2} m v^2");

  const updatePreview = () => {
    try {
      katex.render(
        sanitizeMathForKatex(textarea.value) || "\\square",
        preview,
        getKatexRenderOptions(opts.displayMode),
      );
    } catch {
      preview.textContent = textarea.value;
    }
  };
  textarea.addEventListener("input", updatePreview);
  updatePreview();

  for (const [label, snippet] of quickSnippets) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "lmdoc-math-snippet-btn";
    btn.textContent = label;
    btn.title = t(`插入 ${snippet}`, `Insert ${snippet}`);
    btn.onclick = () => {
      const start = textarea.selectionStart ?? textarea.value.length;
      const end = textarea.selectionEnd ?? textarea.value.length;
      textarea.setRangeText(snippet, start, end, "end");
      updatePreview();
      textarea.focus();
    };
    snippetsBar.appendChild(btn);
  }

  const actions = document.createElement("div");
  actions.className = "lmdoc-math-popover-actions";

  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "lmdoc-btn lmdoc-btn-ghost";
  cancelBtn.textContent = t("取消 (Esc)", "Cancel (Esc)");
  cancelBtn.onclick = () => closeActivePopover();

  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.className = "lmdoc-btn lmdoc-btn-primary";
  saveBtn.textContent = t("应用 (⌘/Ctrl+Enter)", "Apply (⌘/Ctrl+Enter)");
  saveBtn.onclick = () => {
    opts.onCommit(textarea.value);
    closeActivePopover();
  };

  textarea.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      closeActivePopover();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      opts.onCommit(textarea.value);
      closeActivePopover();
    }
  });

  actions.append(cancelBtn, saveBtn);
  popover.append(header, preview, snippetsBar, textarea, actions);
  document.body.appendChild(popover);

  const rect = opts.anchor.getBoundingClientRect();
  const popH = popover.offsetHeight || 280;
  const popW = popover.offsetWidth || 440;
  const topPos = rect.bottom + 8 + popH > window.innerHeight
    ? Math.max(12, rect.top - popH - 8)
    : Math.max(12, rect.bottom + 8);
  popover.style.top = `${topPos}px`;
  popover.style.left = `${Math.max(16, Math.min(window.innerWidth - popW - 16, rect.left))}px`;

  activePopover = popover;
  activePopoverOwner = opts.owner;
  activeOutsidePointerDown = (e: PointerEvent) => {
    const target = e.target as Node | null;
    if (target && !popover.contains(target) && !opts.anchor.contains(target)) {
      closeActivePopover();
    }
  };
  document.addEventListener("pointerdown", activeOutsidePointerDown, true);
  textarea.focus();
}

const KATEX_MACROS: Record<string, string> = {
  // Physics / quantum mechanics macros (physics package)
  "\\dd": "\\mathrm{d}",
  "\\dv": "\\frac{\\mathrm{d}#1}{\\mathrm{d}#2}",
  "\\pdv": "\\frac{\\partial #1}{\\partial #2}",
  "\\bra": "\\langle #1 |",
  "\\ket": "| #1 \\rangle",
  "\\braket": "\\langle #1 \\rangle",
  "\\abs": "\\left| #1 \\right|",
  "\\norm": "\\left\\| #1 \\right\\|",
  "\\grad": "\\nabla",
  "\\curl": "\\nabla \\times",
  "\\laplacian": "\\nabla^{2}",
  "\\order": "\\mathcal{O}\\left(#1\\right)",
  "\\eval": "\\left. #1 \\right|",
  "\\qty": "#1",
  // Chemistry (`mhchem`) fallback macros
  "\\ce": "\\mathrm{#1}",
  "\\pu": "\\mathrm{#1}",
  // `siunitx` unit & quantity macros
  "\\SI": "#1\\,\\mathrm{#2}",
  "\\si": "\\mathrm{#1}",
  "\\unit": "\\mathrm{#1}",
  "\\num": "#1",
  "\\ang": "#1^{\\circ}",
  "\\per": "/",
  "\\meter": "\\mathrm{m}",
  "\\metre": "\\mathrm{m}",
  "\\second": "\\mathrm{s}",
  "\\kelvin": "\\mathrm{K}",
  "\\tesla": "\\mathrm{T}",
  "\\ampere": "\\mathrm{A}",
  "\\volt": "\\mathrm{V}",
  "\\watt": "\\mathrm{W}",
  "\\joule": "\\mathrm{J}",
  "\\newton": "\\mathrm{N}",
  "\\pascal": "\\mathrm{Pa}",
  "\\hertz": "\\mathrm{Hz}",
  "\\ohm": "\\Omega",
  "\\gram": "\\mathrm{g}",
  "\\kilogram": "\\mathrm{kg}",
  "\\milli": "\\mathrm{m}",
  "\\micro": "\\mu",
  "\\nano": "\\mathrm{n}",
  "\\pico": "\\mathrm{p}",
  "\\kilo": "\\mathrm{k}",
  "\\mega": "\\mathrm{M}",
  "\\giga": "\\mathrm{G}",
  "\\centi": "\\mathrm{c}",
  "\\squared": "^{2}",
  "\\cubed": "^{3}",
  // AMS / mathtools / RevTeX / Unicode-math aliases
  "\\argmax": "\\operatorname*{arg\\,max}",
  "\\argmin": "\\operatorname*{arg\\,min}",
  "\\llbracket": "[\\![",
  "\\rrbracket": "]\\!]",
  "\\coloneq": "\\coloneqq",
  "\\eqcolon": "\\eqqcolon",
  "\\nicefrac": "\\tfrac{#1}{#2}",
  "\\sfrac": "\\tfrac{#1}{#2}",
  "\\widecheck": "\\check{#1}",
  "\\ddddot": "\\dddot{#1}",
  "\\degree": "^{\\circ}",
  "\\celsius": "^{\\circ}\\mathrm{C}",
  "\\AA": "\\text{\\AA}",
  "\\angstrom": "\\text{\\AA}",
  "\\symbf": "\\boldsymbol{#1}",
  "\\symrm": "\\mathrm{#1}",
  "\\symit": "\\mathit{#1}",
  "\\symbb": "\\mathbb{#1}",
  "\\symcal": "\\mathcal{#1}",
  "\\mathbbm": "\\mathbb{#1}",
  "\\ensuremath": "#1",
  "\\textsuperscript": "^{\\text{#1}}",
  "\\textsubscript": "_{\\text{#1}}",
  "\\shoveleft": "#1",
  "\\shoveright": "#1",
  "\\hdotsfor": "\\cdots",
  "\\mathlarger": "#1",
  "\\mathsmaller": "#1",
  "\\sideset": "{#1}{#2}",
  "\\prescript": "{}^{#1}_{#2}#3",
  "\\cancelto": "#2",
};

export function getKatexRenderOptions(displayMode: boolean): katex.KatexOptions {
  return {
    displayMode,
    throwOnError: false,
    strict: false,
    macros: { ...KATEX_MACROS },
  };
}

const GLUED_SYMBOL_RE =
  /\\(varepsilon|vartheta|varsigma|varkappa|upsilon|epsilon|omicron|partial|lambda|varphi|varrho|varpi|Lambda|alpha|gamma|delta|theta|kappa|sigma|omega|nabla|times|infty|Delta|Gamma|Theta|Sigma|Omega|beta|zeta|iota|cdot|perp|hbar|eta|rho|tau|phi|chi|psi|Phi|Psi|mu|nu|xi|pi|Pi|Xi|cal|rm|bf|it)([A-Z][A-Za-z]*)\b/g;
const GLUED_WRAPPER_RE =
  /\\(mathcal|mathbf|mathrm|mathbb|tilde|vec|hat|bar)([A-Z])\b/g;
const OVER_ESCAPED_NORM_RE = /(\\(?:left|right|[Bb]igg?[lr]?))\\{2,}(\|)/g;

const UNICODE_SUP_MAP: Record<string, string> = {
  "⁰": "0", "¹": "1", "²": "2", "³": "3", "⁴": "4",
  "⁵": "5", "⁶": "6", "⁷": "7", "⁸": "8", "⁹": "9",
  "⁺": "+", "⁻": "-", "⁼": "=", "⁽": "(", "⁾": ")",
  "ᵃ": "a", "ᵇ": "b", "ᶜ": "c", "ᵈ": "d", "ᵉ": "e",
  "ᶠ": "f", "ᵍ": "g", "ʰ": "h", "ⁱ": "i", "ʲ": "j",
  "ᵏ": "k", "ˡ": "l", "ᵐ": "m", "ⁿ": "n", "ᵒ": "o",
  "ᵖ": "p", "ʳ": "r", "ˢ": "s", "ᵗ": "t", "ᵘ": "u",
  "ᵛ": "v", "ʷ": "w", "ˣ": "x", "ʸ": "y", "ᶻ": "z",
  "ᴬ": "A", "ᴮ": "B", "ᴰ": "D", "ᴱ": "E", "ᴳ": "G",
  "ᴴ": "H", "ᴵ": "I", "ᴶ": "J", "ᴷ": "K", "ᴸ": "L",
  "ᴹ": "M", "ᴺ": "N", "ᴼ": "O", "ᴾ": "P", "ᴿ": "R",
  "ᵀ": "T", "ᵁ": "U", "ⱽ": "V", "ᵂ": "W",
  "ᵅ": "\\alpha", "ᵝ": "\\beta", "ᵞ": "\\gamma", "ᵟ": "\\delta",
  "ᵋ": "\\varepsilon", "ᶿ": "\\theta", "ᶥ": "\\iota",
  "ᶲ": "\\phi", "ᵠ": "\\phi", "ᵡ": "\\chi",
};

const UNICODE_SUB_MAP: Record<string, string> = {
  "₀": "0", "₁": "1", "₂": "2", "₃": "3", "₄": "4",
  "₅": "5", "₆": "6", "₇": "7", "₈": "8", "₉": "9",
  "₊": "+", "₋": "-", "₌": "=", "₍": "(", "₎": ")",
  "ₐ": "a", "ₑ": "e", "ₕ": "h", "ᵢ": "i", "ⱼ": "j",
  "ₖ": "k", "ₗ": "l", "ₘ": "m", "ₙ": "n", "ₒ": "o",
  "ₚ": "p", "ᵣ": "r", "ₛ": "s", "ₜ": "t", "ᵤ": "u",
  "ᵥ": "v", "ₓ": "x",
  "ᵦ": "\\beta", "ᵧ": "\\gamma", "ᵨ": "\\rho", "ᵩ": "\\phi", "ᵪ": "\\chi",
};

function findTextGroupEnd(latex: string, start: number): number | null {
  const m = latex.slice(start).match(/^\\(?:text|textrm|textbf|textit|textsf|texttt|textnormal|mbox|hbox|intertext|shortintertext)\s*\{/);
  if (!m) return null;
  let depth = 1;
  let j = start + m[0].length;
  while (j < latex.length && depth > 0) {
    if (latex[j] === "\\" && j + 1 < latex.length) {
      j += 2;
      continue;
    }
    if (latex[j] === "{") depth += 1;
    else if (latex[j] === "}") depth -= 1;
    j += 1;
  }
  return j;
}

function unwrapInlineMathInText(latex: string): string {
  if (!latex.includes("$")) return latex;
  let out = "";
  let i = 0;
  while (i < latex.length) {
    if (latex[i] === "\\") {
      const end = findTextGroupEnd(latex, i);
      if (end !== null) {
        const group = latex.slice(i, end);
        const braceIdx = group.indexOf("{");
        const cmd = group.slice(0, braceIdx);
        const body = group.slice(braceIdx + 1, group.endsWith("}") ? -1 : undefined);
        // Count unescaped `$`
        let dollars = 0;
        for (let k = 0; k < body.length; k++) {
          if (body[k] === "\\" && k + 1 < body.length) {
            k += 1;
            continue;
          }
          if (body[k] === "$") dollars += 1;
        }
        if (dollars >= 2 && dollars % 2 === 0) {
          let cur = "";
          let inMath = false;
          for (let k = 0; k < body.length; k++) {
            if (body[k] === "\\" && k + 1 < body.length) {
              cur += body.slice(k, k + 2);
              k += 1;
              continue;
            }
            if (body[k] === "$") {
              if (inMath) out += cur;
              else if (cur.length > 0) out += `${cmd}{${cur}}`;
              cur = "";
              inMath = !inMath;
              continue;
            }
            cur += body[k];
          }
          if (cur.length > 0) {
            out += inMath ? cur : `${cmd}{${cur}}`;
          }
          i = end;
          continue;
        }
        out += group;
        i = end;
        continue;
      }
    }
    out += latex[i];
    i += 1;
  }
  return out;
}

const UNICODE_MATH_SYMBOL_MAP: Record<string, string> = {
  "ℝ": "\\mathbb{R}",
  "ℂ": "\\mathbb{C}",
  "ℤ": "\\mathbb{Z}",
  "ℕ": "\\mathbb{N}",
  "ℚ": "\\mathbb{Q}",
  "∅": "\\emptyset",
  "∞": "\\infty",
  "∀": "\\forall",
  "∃": "\\exists",
  "∈": "\\in",
  "∉": "\\notin",
  "⊆": "\\subseteq",
  "⊂": "\\subset",
  "∪": "\\cup",
  "∩": "\\cap",
  "⇒": "\\Rightarrow",
  "⇐": "\\Leftarrow",
  "⇔": "\\Leftrightarrow",
  "→": "\\to",
  "←": "\\leftarrow",
  "↔": "\\leftrightarrow",
  "≤": "\\le",
  "≥": "\\ge",
  "≠": "\\ne",
  "≈": "\\approx",
  "±": "\\pm",
  "∓": "\\mp",
  "×": "\\times",
  "÷": "\\div",
  "·": "\\cdot",
  "∇": "\\nabla",
  "∂": "\\partial",
};

function normalizeUnicodeOutsideText(latex: string): string {
  let out = "";
  let i = 0;
  while (i < latex.length) {
    if (latex[i] === "\\") {
      const end = findTextGroupEnd(latex, i);
      if (end !== null) {
        out += latex.slice(i, end);
        i = end;
        continue;
      }
    }
    const ch = latex[i];
    if (UNICODE_SUP_MAP[ch]) {
      let sup = "";
      let prevCmd = false;
      while (i < latex.length && UNICODE_SUP_MAP[latex[i]]) {
        const tok = UNICODE_SUP_MAP[latex[i]];
        if (prevCmd && /^[A-Za-z]/.test(tok)) sup += " ";
        sup += tok;
        prevCmd = tok.startsWith("\\");
        i += 1;
      }
      out += out.endsWith("^") ? `{${sup}}` : `^{${sup}}`;
      continue;
    }
    if (UNICODE_SUB_MAP[ch]) {
      let sub = "";
      let prevCmd = false;
      while (i < latex.length && UNICODE_SUB_MAP[latex[i]]) {
        const tok = UNICODE_SUB_MAP[latex[i]];
        if (prevCmd && /^[A-Za-z]/.test(tok)) sub += " ";
        sub += tok;
        prevCmd = tok.startsWith("\\");
        i += 1;
      }
      out += out.endsWith("_") ? `{${sub}}` : `_{${sub}}`;
      continue;
    }
    const mappedSym = UNICODE_MATH_SYMBOL_MAP[ch];
    if (mappedSym) {
      out += mappedSym;
      if (!mappedSym.endsWith("}") && i + 1 < latex.length && /[A-Za-z]/.test(latex[i + 1])) {
        out += " ";
      }
      i += 1;
      continue;
    }
    switch (ch) {
      case "＝":
        out += "=";
        break;
      case "＋":
        out += "+";
        break;
      case "－":
      case "−":
        out += "-";
        break;
      case "＜":
        out += "<";
        break;
      case "＞":
        out += ">";
        break;
      case "（":
        out += "(";
        break;
      case "）":
        out += ")";
        break;
      case "［":
        out += "[";
        break;
      case "］":
        out += "]";
        break;
      case "，":
        out += ",";
        break;
      case "：":
        out += ":";
        break;
      case "；":
        out += ";";
        break;
      case "／":
        out += "/";
        break;
      case "｜":
        out += "|";
        break;
      case "！":
        out += "!";
        break;
      case "′":
        out += "'";
        break;
      case "″":
        out += "''";
        break;
      case "‴":
        out += "'''";
        break;
      case "½":
        out += "\\frac{1}{2}";
        break;
      case "⅓":
        out += "\\frac{1}{3}";
        break;
      case "⅔":
        out += "\\frac{2}{3}";
        break;
      case "¼":
        out += "\\frac{1}{4}";
        break;
      case "¾":
        out += "\\frac{3}{4}";
        break;
      default:
        out += ch;
    }
    i += 1;
  }
  return out;
}

function consumeBalancedBraces(s: string, start: number): number {
  let depth = 0;
  let j = start;
  while (j < s.length) {
    if (s[j] === "\\" && j + 1 < s.length) {
      j += 2;
      continue;
    }
    if (s[j] === "{") depth += 1;
    else if (s[j] === "}") {
      depth -= 1;
      if (depth === 0) return j + 1;
    }
    j += 1;
  }
  return s.length;
}

function repairDoubleScripts(latex: string): string {
  if (!latex.includes("_") && !latex.includes("^")) return latex;
  let out = "";
  let i = 0;
  let atomStart: number | null = null;
  let hasSub = false;
  let hasSup = false;

  while (i < latex.length) {
    const ch = latex[i];
    if (/\s/.test(ch)) {
      out += ch;
      i += 1;
      continue;
    }
    if (ch === "\\") {
      const textEnd = findTextGroupEnd(latex, i);
      if (textEnd !== null) {
        atomStart = out.length;
        hasSub = false;
        hasSup = false;
        out += latex.slice(i, textEnd);
        i = textEnd;
        continue;
      }
      if (i + 1 < latex.length && /[A-Za-z]/.test(latex[i + 1])) {
        let j = i + 1;
        while (j < latex.length && /[A-Za-z]/.test(latex[j])) j += 1;
        const cmd = latex.slice(i + 1, j);
        if (cmd === "limits" || cmd === "nolimits") {
          out += latex.slice(i, j);
          i = j;
          continue;
        }
        atomStart = out.length;
        hasSub = false;
        hasSup = false;
        out += latex.slice(i, j);
        i = j;
        continue;
      }
      atomStart = out.length;
      hasSub = false;
      hasSup = false;
      out += latex.slice(i, i + 2);
      i += 2;
      continue;
    }
    if (ch === "{") {
      const end = consumeBalancedBraces(latex, i);
      const inner = latex.slice(i + 1, latex[end - 1] === "}" ? end - 1 : end);
      atomStart = out.length;
      hasSub = false;
      hasSup = false;
      out += "{" + repairDoubleScripts(inner) + (latex[end - 1] === "}" ? "}" : "");
      i = end;
      continue;
    }
    if (ch === "'") {
      if (atomStart !== null) hasSup = true;
      out += ch;
      i += 1;
      continue;
    }
    if (ch === "_" || ch === "^") {
      const isSub = ch === "_";
      if ((isSub && hasSub) || (!isSub && hasSup)) {
        if (atomStart !== null) {
          out = out.slice(0, atomStart) + "{" + out.slice(atomStart) + "}";
        }
        hasSub = isSub;
        hasSup = !isSub;
      } else if (isSub) {
        hasSub = true;
      } else {
        hasSup = true;
      }
      out += ch;
      i += 1;
      while (i < latex.length && /\s/.test(latex[i])) {
        out += latex[i];
        i += 1;
      }
      if (i < latex.length) {
        if (latex[i] === "{") {
          const end = consumeBalancedBraces(latex, i);
          const inner = latex.slice(i + 1, latex[end - 1] === "}" ? end - 1 : end);
          out += "{" + repairDoubleScripts(inner) + (latex[end - 1] === "}" ? "}" : "");
          i = end;
        } else if (latex[i] === "\\" && i + 1 < latex.length) {
          if (/[A-Za-z]/.test(latex[i + 1])) {
            let j = i + 1;
            while (j < latex.length && /[A-Za-z]/.test(latex[j])) j += 1;
            out += latex.slice(i, j);
            i = j;
          } else {
            out += latex.slice(i, i + 2);
            i += 2;
          }
        } else {
          out += latex[i];
          i += 1;
        }
      }
      continue;
    }
    atomStart = out.length;
    hasSub = false;
    hasSup = false;
    out += ch;
    i += 1;
  }
  return out;
}

function balanceLeftRightDelimiters(latex: string): string {
  if (!latex.includes("\\left") && !latex.includes("\\right")) return latex;
  let out = "";
  let openLeft = 0;
  let i = 0;
  while (i < latex.length) {
    if (latex.startsWith("\\\\", i)) {
      while (openLeft > 0) {
        out += "\\right.";
        openLeft -= 1;
      }
      out += "\\\\";
      i += 2;
      continue;
    }
    if (latex[i] === "\\" && i + 1 < latex.length && /[A-Za-z]/.test(latex[i + 1])) {
      let j = i + 1;
      while (j < latex.length && /[A-Za-z]/.test(latex[j])) j += 1;
      const cmd = latex.slice(i + 1, j);
      if (cmd === "left") {
        openLeft += 1;
        out += "\\left";
        i = j;
        continue;
      }
      if (cmd === "right") {
        if (openLeft > 0) {
          openLeft -= 1;
          out += "\\right";
          i = j;
          continue;
        }
        let nextI = j;
        while (nextI < latex.length && latex[nextI] === " ") nextI += 1;
        i = latex[nextI] === "." ? nextI + 1 : j;
        continue;
      }
      if (cmd === "end") {
        while (openLeft > 0) {
          out += "\\right.";
          openLeft -= 1;
        }
      }
      out += latex.slice(i, j);
      i = j;
      continue;
    }
    out += latex[i];
    i += 1;
  }
  while (openLeft > 0) {
    out += "\\right.";
    openLeft -= 1;
  }
  return out;
}

function balanceBracesConservatively(latex: string): string {
  let out = "";
  let depth = 0;
  for (let i = 0; i < latex.length; i++) {
    const ch = latex[i];
    if (ch === "\\" && i + 1 < latex.length) {
      out += latex.slice(i, i + 2);
      i += 1;
      continue;
    }
    if (ch === "{") {
      depth += 1;
      out += ch;
    } else if (ch === "}") {
      if (depth > 0) {
        depth -= 1;
        out += ch;
      }
    } else {
      out += ch;
    }
  }
  if (depth > 0 && depth <= 4) {
    out += "}".repeat(depth);
  }
  return out;
}

export function sanitizeMathForKatex(latex: string): string {
  let s = latex.replace(/[\u200B\uFEFF\u2060\u00AD]/g, "");
  s = s.replace(OVER_ESCAPED_NORM_RE, "$1\\$2");
  const trailingBs = s.match(/\\+$/)?.[0].length ?? 0;
  if (trailingBs % 2 === 1) {
    s = s.slice(0, -1);
  }
  s = unwrapInlineMathInText(s);
  s = normalizeUnicodeOutsideText(s);
  s = s
    .replace(GLUED_SYMBOL_RE, "\\$1 $2")
    .replace(GLUED_WRAPPER_RE, "\\$1{$2}")
    .replace(/\\operatornamewithlimits\b/g, "\\operatorname*")
    .replace(/\\(?:widebar|overbar)\b/g, "\\overline")
    .replace(/\\underbar\b/g, "\\underline")
    .replace(/\\ddfrac\b/g, "\\dfrac")
    .replace(/\\hdots\b/g, "\\dots")
    .replace(/\\(?:dotsb|dotsi|dotsm)\b/g, "\\cdots")
    .replace(/\\(?:dotsc|dotso)\b/g, "\\ldots")
    .replace(/\\hbox\b/g, "\\text");
  s = repairDoubleScripts(s);
  s = balanceLeftRightDelimiters(s);
  return balanceBracesConservatively(s);
}
