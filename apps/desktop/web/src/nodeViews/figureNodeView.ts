import type { Node as PMNode } from "prosemirror-model";
import type { EditorView, NodeView } from "prosemirror-view";
import { onLocaleChange, t } from "../i18n";
import { openInputModal } from "../ui/inputModal";
import { LMDOC_CACHE_PREFIX, resolveImageSrcForDisplay } from "../utils/imageCache";

let mermaidModulePromise: Promise<typeof import("mermaid")["default"]> | null = null;
let mermaidCounter = 0;

type FigureAlign = "left" | "center" | "right";
const WIDTH_PRESETS = [30, 50, 75, 100] as const;

async function getMermaid(): Promise<typeof import("mermaid")["default"]> {
  if (!mermaidModulePromise) {
    mermaidModulePromise = import("mermaid").then((mod) => {
      const m = mod.default;
      m.initialize({
        startOnLoad: false,
        theme: "neutral",
        securityLevel: "strict",
      });
      return m;
    });
  }
  return mermaidModulePromise;
}

/**
 * Rasterizes a rendered Mermaid `<svg>` element to a crisp 2x-DPI PNG data URI
 * so `lmdoc-docx` can embed it directly as a native Word DrawingML picture.
 */
export async function rasterizeSvgToPngDataUrl(svgEl: SVGSVGElement): Promise<string | null> {
  try {
    const rect = svgEl.getBoundingClientRect();
    const width = Math.max(240, Math.round(rect.width || 640));
    const height = Math.max(120, Math.round(rect.height || 320));
    const scale = 2;

    const cloned = svgEl.cloneNode(true) as SVGSVGElement;
    cloned.setAttribute("xmlns", "http://www.w3.org/2000/svg");
    cloned.setAttribute("width", String(width));
    cloned.setAttribute("height", String(height));

    const svgStr = new XMLSerializer().serializeToString(cloned);
    const svgBlob = new Blob([svgStr], { type: "image/svg+xml;charset=utf-8" });
    const url = URL.createObjectURL(svgBlob);

    try {
      const img = await new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = (e) => reject(e);
        el.src = url;
      });
      const canvas = document.createElement("canvas");
      canvas.width = width * scale;
      canvas.height = height * scale;
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.fillStyle = "#FFFFFF";
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.scale(scale, scale);
      ctx.drawImage(img, 0, 0, width, height);
      return canvas.toDataURL("image/png");
    } finally {
      URL.revokeObjectURL(url);
    }
  } catch {
    return null;
  }
}

function normalizeAlign(raw: unknown): FigureAlign {
  if (raw === "left" || raw === "right") return raw;
  return "center";
}

function normalizeWidthPct(raw: unknown): number | null {
  if (typeof raw !== "number" || !Number.isFinite(raw)) return null;
  return Math.max(15, Math.min(100, Math.round(raw)));
}

/**
 * Parses and sanitizes an inline `<svg>` string so arbitrary LLM-generated SVG charts/diagrams
 * render safely without `<script>`, `<foreignObject>`, inline `on*` handlers, or `javascript:` URLs.
 */
function sanitizeInlineSvg(rawSvg: string): SVGSVGElement | null {
  try {
    const parser = new DOMParser();
    const doc = parser.parseFromString(rawSvg, "image/svg+xml");
    if (doc.querySelector("parsererror")) return null;
    const svg = doc.documentElement;
    if (!svg || svg.tagName.toLowerCase() !== "svg") return null;

    for (const bad of Array.from(svg.querySelectorAll("script, foreignObject, iframe, object, embed"))) {
      bad.remove();
    }
    const allEls = [svg, ...Array.from(svg.querySelectorAll("*"))];
    for (const el of allEls) {
      for (const attr of Array.from(el.attributes)) {
        const name = attr.name.toLowerCase();
        const val = attr.value.trim().toLowerCase();
        if (name.startsWith("on") || ((name === "href" || name === "xlink:href") && val.startsWith("javascript:"))) {
          el.removeAttribute(attr.name);
        }
      }
    }
    return document.importNode(svg, true) as unknown as SVGSVGElement;
  } catch {
    return null;
  }
}

/**
 * Interactive Figure NodeView rendering Mermaid diagrams as live SVG (with inline source editor toggle
 * and automatic PNG rasterization cache for lossless DOCX export) or cached/remote images with
 * WYSIWYG block-level layout controls (width presets, drag-resize handle, alignment, caption, delete).
 */
export class FigureNodeView implements NodeView {
  dom: HTMLElement;
  private bodyEl: HTMLElement;
  private captionEl: HTMLElement;
  private node: PMNode;
  private view: EditorView;
  private getPos: () => number | undefined;
  private editingSource = false;
  private destroyed = false;
  private renderSeq = 0;
  private activeResizeCleanup: (() => void) | null = null;
  private unsubLocale: (() => void) | null = null;

  constructor(node: PMNode, view: EditorView, getPos: () => number | undefined) {
    this.node = node;
    this.view = view;
    this.getPos = getPos;

    this.dom = document.createElement("figure");
    this.dom.className = "lmdoc-figure";

    this.bodyEl = document.createElement("div");
    this.bodyEl.className = "lmdoc-figure-body";

    this.captionEl = document.createElement("figcaption");
    this.captionEl.className = "lmdoc-figure-caption";

    this.dom.append(this.bodyEl, this.captionEl);
    this.render();
    this.unsubLocale = onLocaleChange(() => {
      if (!this.destroyed) this.render();
    });
  }

  private updateAttrs(patch: Record<string, unknown>): void {
    const pos = this.getPos();
    if (pos === undefined) return;
    const tr = this.view.state.tr.setNodeMarkup(pos, undefined, {
      ...this.node.attrs,
      ...patch,
    });
    this.view.dispatch(tr);
  }

  private deleteFigure(): void {
    const pos = this.getPos();
    if (pos === undefined) return;
    const tr = this.view.state.tr.delete(pos, pos + this.node.nodeSize);
    this.view.dispatch(tr);
    this.view.focus();
  }

  private editCaption(): void {
    const pos = this.getPos();
    if (pos === undefined) return;
    const current = String(this.node.attrs.caption ?? "");
    openInputModal({
      title: t("编辑图注（留空可清除）", "Edit Figure Caption (leave empty to clear)"),
      placeholder: t("例如：图 1：系统架构图", "e.g., Figure 1: System Architecture"),
      initialValue: current,
      onConfirm: (next) => {
        this.updateAttrs({ caption: next.trim() || null });
        this.view.focus();
      },
      onCancel: () => this.view.focus(),
    });
  }

  private buildLayoutToolbar(extraButtons: HTMLButtonElement[] = []): HTMLElement {
    const toolbar = document.createElement("div");
    toolbar.className = "lmdoc-figure-toolbar";

    const currentWidth = normalizeWidthPct(this.node.attrs.width_pct);
    const currentAlign = normalizeAlign(this.node.attrs.align);

    for (const pct of WIDTH_PRESETS) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "lmdoc-btn lmdoc-btn-xs";
      if (currentWidth === pct) btn.classList.add("is-active");
      btn.textContent = `${pct}%`;
      btn.title = t(`图片宽度设为版心 ${pct}%`, `Set width to ${pct}% of content area`);
      btn.onclick = () => this.updateAttrs({ width_pct: pct });
      toolbar.appendChild(btn);
    }

    const sep1 = document.createElement("span");
    sep1.className = "lmdoc-figure-toolbar-sep";
    toolbar.appendChild(sep1);

    const alignItems: Array<{ value: FigureAlign; label: string; title: string }> = [
      { value: "left", label: t("左", "L"), title: t("左对齐", "Align Left") },
      { value: "center", label: t("中", "C"), title: t("居中对齐", "Align Center") },
      { value: "right", label: t("右", "R"), title: t("右对齐", "Align Right") },
    ];
    for (const item of alignItems) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "lmdoc-btn lmdoc-btn-xs";
      if (currentAlign === item.value) btn.classList.add("is-active");
      btn.textContent = item.label;
      btn.title = item.title;
      btn.onclick = () => this.updateAttrs({ align: item.value });
      toolbar.appendChild(btn);
    }

    const sep2 = document.createElement("span");
    sep2.className = "lmdoc-figure-toolbar-sep";
    toolbar.appendChild(sep2);

    const capBtn = document.createElement("button");
    capBtn.type = "button";
    capBtn.className = "lmdoc-btn lmdoc-btn-xs";
    capBtn.textContent = this.node.attrs.caption
      ? t("编辑图注", "Edit Caption")
      : t("添加图注", "Add Caption");
    capBtn.onclick = () => this.editCaption();
    toolbar.appendChild(capBtn);

    for (const extra of extraButtons) {
      toolbar.appendChild(extra);
    }

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.className = "lmdoc-btn lmdoc-btn-xs lmdoc-figure-del-btn";
    delBtn.textContent = t("删除", "Delete");
    delBtn.title = t("删除此图片", "Delete Figure");
    delBtn.onclick = () => this.deleteFigure();
    toolbar.appendChild(delBtn);

    return toolbar;
  }

  private attachResizeHandle(wrap: HTMLElement, align: FigureAlign): void {
    const handle = document.createElement("div");
    handle.className = "lmdoc-figure-resize-handle";
    handle.title = t("拖动调整图片宽度（15%–100%）", "Drag to resize width (15%–100%)");

    const badge = document.createElement("span");
    badge.className = "lmdoc-figure-size-badge";
    wrap.append(handle, badge);

    handle.addEventListener("mousedown", (e) => {
      e.preventDefault();
      e.stopPropagation();

      const containerWidth = this.bodyEl.clientWidth || 600;
      const startX = e.clientX;
      const startWidthPx = wrap.getBoundingClientRect().width;
      const multiplier = align === "center" ? 2 : 1;
      let latestPct = Math.max(15, Math.min(100, Math.round((startWidthPx / containerWidth) * 100)));

      wrap.classList.add("is-resizing");
      wrap.dataset.sized = "true";
      badge.textContent = `${latestPct}%`;

      const onMove = (moveEvt: MouseEvent) => {
        const dx = (moveEvt.clientX - startX) * multiplier;
        const nextWidthPx = Math.max(containerWidth * 0.15, Math.min(containerWidth, startWidthPx + dx));
        latestPct = Math.max(15, Math.min(100, Math.round((nextWidthPx / containerWidth) * 100)));
        wrap.style.width = `${latestPct}%`;
        badge.textContent = `${latestPct}%`;
      };

      const cleanupListeners = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
        wrap.classList.remove("is-resizing");
        if (this.activeResizeCleanup === cleanupListeners) {
          this.activeResizeCleanup = null;
        }
      };

      const onUp = () => {
        cleanupListeners();
        if (!this.destroyed) {
          this.updateAttrs({ width_pct: latestPct });
        }
      };

      this.activeResizeCleanup?.();
      this.activeResizeCleanup = cleanupListeners;
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    });
  }

  private render(): void {
    const caption = this.node.attrs.caption ? String(this.node.attrs.caption) : "";
    const align = normalizeAlign(this.node.attrs.align);
    const widthPct = normalizeWidthPct(this.node.attrs.width_pct);

    this.dom.dataset.align = align;
    this.captionEl.textContent = caption;
    this.captionEl.style.display = caption ? "block" : "none";

    if (this.node.attrs.diagram_kind === "mermaid") {
      this.renderMermaid(widthPct, align);
    } else if (this.node.attrs.diagram_kind === "svg") {
      this.renderSvg(widthPct, align);
    } else if (this.node.attrs.src) {
      this.renderImage(String(this.node.attrs.src), widthPct, align);
    } else {
      this.bodyEl.innerHTML = "";
      this.bodyEl.appendChild(this.buildLayoutToolbar());
      const placeholder = document.createElement("div");
      placeholder.className = "lmdoc-figure-error";
      placeholder.textContent = t(
        `[图片占位: ${this.node.attrs.alt ?? "未命名"}]`,
        `[Image Placeholder: ${this.node.attrs.alt ?? "Untitled"}]`
      );
      this.bodyEl.appendChild(placeholder);
    }
  }

  private renderImage(src: string, widthPct: number | null, align: FigureAlign): void {
    const seq = ++this.renderSeq;
    this.bodyEl.innerHTML = "";
    this.bodyEl.appendChild(this.buildLayoutToolbar());

    const wrap = document.createElement("div");
    wrap.className = "lmdoc-figure-img-wrap";
    if (widthPct !== null) {
      wrap.style.width = `${widthPct}%`;
      wrap.dataset.sized = "true";
    }

    const img = document.createElement("img");
    img.alt = String(this.node.attrs.alt ?? "");
    img.className = "lmdoc-figure-img";
    img.referrerPolicy = "no-referrer";
    img.dataset.lmdocSrc = src;

    const errBox = document.createElement("div");
    errBox.className = "lmdoc-figure-error";
    errBox.style.display = "none";

    img.onerror = () => {
      if (this.destroyed || seq !== this.renderSeq) return;
      img.style.display = "none";
      errBox.style.display = "block";
      const displaySrc = src.length > 96 ? `${src.slice(0, 93)}…` : src;
      errBox.textContent = src.startsWith(LMDOC_CACHE_PREFIX)
        ? t(`本地缓存图片缺失：${displaySrc}`, `Cached local image missing: ${displaySrc}`)
        : t(
            `远程图片加载失败（可能受防盗链或网络限制）：${displaySrc}`,
            `Failed to load remote image (hotlink or network issue): ${displaySrc}`
          );
    };

    wrap.appendChild(img);
    this.attachResizeHandle(wrap, align);
    this.bodyEl.append(wrap, errBox);

    if (src.startsWith(LMDOC_CACHE_PREFIX)) {
      void resolveImageSrcForDisplay(src).then((resolved) => {
        if (this.destroyed || seq !== this.renderSeq) return;
        if (resolved) {
          img.src = resolved;
        } else {
          img.style.display = "none";
          errBox.style.display = "block";
          errBox.textContent = t(`本地缓存图片不可用：${src}`, `Cached local image unavailable: ${src}`);
        }
      });
    } else {
      img.src = src;
    }
  }

  private renderMermaid(widthPct: number | null, align: FigureAlign): void {
    const source = String(this.node.attrs.diagram_source ?? "");
    this.bodyEl.innerHTML = "";

    const toggleBtn = document.createElement("button");
    toggleBtn.type = "button";
    toggleBtn.className = "lmdoc-btn lmdoc-btn-xs";
    toggleBtn.textContent = this.editingSource
      ? t("完成预览", "Preview")
      : t("编辑 Mermaid 源码", "Edit Mermaid");
    toggleBtn.onclick = () => {
      if (this.editingSource) {
        const activeTa = this.bodyEl.querySelector<HTMLTextAreaElement>(".lmdoc-mermaid-editor");
        const nextSource = activeTa?.value;
        this.editingSource = false;
        if (nextSource !== undefined && nextSource !== source) {
          this.updateAttrs({ src: null, diagram_source: nextSource });
          return;
        }
        this.render();
        return;
      }
      this.editingSource = true;
      this.render();
    };

    this.bodyEl.appendChild(this.buildLayoutToolbar([toggleBtn]));

    if (this.editingSource) {
      const textarea = document.createElement("textarea");
      textarea.className = "lmdoc-mermaid-editor";
      textarea.value = source;
      textarea.rows = 6;
      textarea.onchange = () => {
        this.updateAttrs({ src: null, diagram_source: textarea.value });
      };
      this.bodyEl.appendChild(textarea);
      return;
    }

    const wrap = document.createElement("div");
    wrap.className = "lmdoc-figure-img-wrap";
    if (widthPct !== null) {
      wrap.style.width = `${widthPct}%`;
      wrap.dataset.sized = "true";
    }

    const svgHost = document.createElement("div");
    svgHost.className = "lmdoc-mermaid-svg";
    wrap.appendChild(svgHost);
    this.attachResizeHandle(wrap, align);
    this.bodyEl.appendChild(wrap);

    const seq = ++this.renderSeq;
    const id = `lmdoc-mmd-${++mermaidCounter}`;
    svgHost.textContent = t("正在渲染 Mermaid 图形…", "Rendering Mermaid diagram…");

    const scheduleIdle = (cb: () => void) => {
      const ric = (window as unknown as { requestIdleCallback?: (fn: () => void, opts?: { timeout: number }) => number }).requestIdleCallback;
      if (typeof ric === "function") {
        ric(cb, { timeout: 250 });
      } else {
        window.setTimeout(cb, 60);
      }
    };

    scheduleIdle(() => {
      if (this.destroyed || seq !== this.renderSeq) return;
      void getMermaid()
        .then((mermaid) => mermaid.render(id, source))
        .then(({ svg }) => {
          if (this.destroyed || seq !== this.renderSeq) return;
          svgHost.innerHTML = svg;
          const svgEl = svgHost.querySelector("svg");
          if (svgEl) {
            scheduleIdle(() => {
              if (this.destroyed || seq !== this.renderSeq) return;
              void rasterizeSvgToPngDataUrl(svgEl).then((pngDataUrl) => {
                if (this.destroyed || seq !== this.renderSeq) return;
                if (pngDataUrl) {
                  this.dom.dataset.renderedPng = pngDataUrl;
                }
              });
            });
          }
        })
        .catch((err) => {
          document.getElementById(`d${id}`)?.remove();
          if (this.destroyed || seq !== this.renderSeq) return;
          svgHost.textContent = t(
            `Mermaid 渲染失败: ${String(err)}`,
            `Mermaid render error: ${String(err)}`
          );
        });
    });
  }

  private renderSvg(widthPct: number | null, align: FigureAlign): void {
    const source = String(this.node.attrs.diagram_source ?? "");
    this.bodyEl.innerHTML = "";

    const toggleBtn = document.createElement("button");
    toggleBtn.type = "button";
    toggleBtn.className = "lmdoc-btn lmdoc-btn-xs";
    toggleBtn.textContent = this.editingSource
      ? t("完成预览", "Preview")
      : t("编辑 SVG 源码", "Edit SVG");
    toggleBtn.onclick = () => {
      if (this.editingSource) {
        const activeTa = this.bodyEl.querySelector<HTMLTextAreaElement>(".lmdoc-mermaid-editor");
        const nextSource = activeTa?.value;
        this.editingSource = false;
        if (nextSource !== undefined && nextSource !== source) {
          this.updateAttrs({ src: null, diagram_source: nextSource });
          return;
        }
        this.render();
        return;
      }
      this.editingSource = true;
      this.render();
    };

    this.bodyEl.appendChild(this.buildLayoutToolbar([toggleBtn]));

    if (this.editingSource) {
      const textarea = document.createElement("textarea");
      textarea.className = "lmdoc-mermaid-editor";
      textarea.value = source;
      textarea.rows = 8;
      textarea.onchange = () => {
        this.updateAttrs({ src: null, diagram_source: textarea.value });
      };
      this.bodyEl.appendChild(textarea);
      return;
    }

    const wrap = document.createElement("div");
    wrap.className = "lmdoc-figure-img-wrap";
    if (widthPct !== null) {
      wrap.style.width = `${widthPct}%`;
      wrap.dataset.sized = "true";
    }

    const svgHost = document.createElement("div");
    svgHost.className = "lmdoc-mermaid-svg";
    wrap.appendChild(svgHost);
    this.attachResizeHandle(wrap, align);
    this.bodyEl.appendChild(wrap);

    const seq = ++this.renderSeq;
    const sanitized = sanitizeInlineSvg(source);
    if (!sanitized) {
      svgHost.textContent = t("SVG 图形源码无效或为空", "SVG source is invalid or empty");
      return;
    }
    svgHost.appendChild(sanitized);
    void rasterizeSvgToPngDataUrl(sanitized).then((pngDataUrl) => {
      if (this.destroyed || seq !== this.renderSeq) return;
      if (pngDataUrl) {
        this.dom.dataset.renderedPng = pngDataUrl;
      }
    });
  }

  update(node: PMNode): boolean {
    if (node.type !== this.node.type) return false;
    const prev = this.node.attrs;
    const next = node.attrs;
    const unchanged =
      prev.src === next.src &&
      prev.alt === next.alt &&
      prev.caption === next.caption &&
      prev.diagram_kind === next.diagram_kind &&
      prev.diagram_source === next.diagram_source &&
      prev.width_pct === next.width_pct &&
      prev.align === next.align;
    this.node = node;
    if (!unchanged) {
      this.render();
    }
    return true;
  }

  destroy(): void {
    this.destroyed = true;
    this.renderSeq++;
    this.activeResizeCleanup?.();
    this.unsubLocale?.();
  }

  stopEvent(event: Event): boolean {
    const target = event.target as HTMLElement | null;
    return Boolean(target?.closest("button, textarea, .lmdoc-figure-resize-handle"));
  }

  ignoreMutation(): boolean {
    return true;
  }
}
