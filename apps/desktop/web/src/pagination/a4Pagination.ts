import { Plugin, PluginKey } from "prosemirror-state";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";
import { t } from "../i18n";

export interface A4PaginationOptions {
  /** Printable content height per page in pixels (derived from paper height - top/bottom margins). */
  pageContentHeightPx: number;
  headerText?: string;
  onPageCountChange?: (pageCount: number) => void;
}

export interface A4PaginationRefresh {
  pageContentHeightPx?: number;
  headerText?: string;
}

interface BreakPoint {
  pos: number;
  prevPage: number;
  headerHtml: string | null;
}

const paginationKey = new PluginKey<DecorationSet>("lmdoc-a4-pagination");
const paginationConfigKey = new PluginKey<A4PaginationRefresh>("lmdoc-a4-pagination-config");
const DIRTY_HEIGHT_THRESHOLD_PX = 2;

/**
 * Triggers an immediate A4 pagination recalculation (e.g., when switching ThemeSpec margins/headers).
 */
export function refreshPagination(view: EditorView, patch: A4PaginationRefresh): void {
  view.dispatch(view.state.tr.setMeta(paginationConfigKey, patch));
}

function currentZoomFactor(): number {
  const stage = document.getElementById("editor-zoom-stage");
  if (!stage) return 1;
  const raw = Number((stage.style as unknown as { zoom?: string }).zoom || "1");
  return Number.isFinite(raw) && raw > 0.2 ? raw : 1;
}

/**
 * Strategy A: Decoration.widget visual A4 pagination engine.
 *
 * - Keeps the underlying ProseMirror document flat (never splits into `<page>` nodes),
 *   preserving cross-page selection, backspace merging, undo/redo, and paste semantics.
 * - Captures immutable page indices (`prevPage` / `totalPages`) per break point so
 *   delayed widget factories always render exact `第 X 页 / 共 N 页` footers.
 */
export function createA4PaginationPlugin(options: A4PaginationOptions): Plugin<DecorationSet> {
  const liveConfig: A4PaginationOptions & { version: number } = { ...options, version: 0 };

  return new Plugin<DecorationSet>({
    key: paginationKey,
    state: {
      init: () => DecorationSet.empty,
      apply(tr, old) {
        const cfgPatch = tr.getMeta(paginationConfigKey) as A4PaginationRefresh | undefined;
        if (cfgPatch) {
          if (typeof cfgPatch.pageContentHeightPx === "number") {
            liveConfig.pageContentHeightPx = cfgPatch.pageContentHeightPx;
          }
          if (typeof cfgPatch.headerText === "string") {
            liveConfig.headerText = cfgPatch.headerText;
          }
          liveConfig.version += 1;
        }
        const meta = tr.getMeta(paginationKey);
        if (meta instanceof DecorationSet) {
          return meta;
        }
        return old.map(tr.mapping, tr.doc);
      },
    },
    props: {
      decorations(state) {
        return paginationKey.getState(state);
      },
    },
    view(editorView) {
      let rafId: number | null = null;
      let debounceTimer: number | null = null;
      let lastPageCount = 1;
      let seenVersion = liveConfig.version;
      const heightCache = new Map<number, number>();
      let pendingForce = false;

      const flushMeasure = () => {
        if (rafId !== null) return;
        rafId = requestAnimationFrame(() => {
          rafId = null;
          const forceNow = pendingForce;
          pendingForce = false;
          const result = recomputePageBreaks(editorView, liveConfig, heightCache, forceNow);
          if (result !== null && result !== lastPageCount) {
            lastPageCount = result;
            liveConfig.onPageCountChange?.(result);
          }
        });
      };

      const scheduleMeasure = (force = false) => {
        if (force) {
          pendingForce = true;
          if (debounceTimer !== null) {
            window.clearTimeout(debounceTimer);
            debounceTimer = null;
          }
          flushMeasure();
          return;
        }
        if (debounceTimer !== null) window.clearTimeout(debounceTimer);
        debounceTimer = window.setTimeout(() => {
          debounceTimer = null;
          flushMeasure();
        }, 60);
      };

      let lastObservedWidth = editorView.dom.clientWidth;
      const observer = new ResizeObserver(() => {
        const nextWidth = editorView.dom.clientWidth;
        if (Math.abs(nextWidth - lastObservedWidth) < 1) return;
        lastObservedWidth = nextWidth;
        scheduleMeasure(true);
      });
      observer.observe(editorView.dom);
      const onCompositionEnd = () => scheduleMeasure(false);
      editorView.dom.addEventListener("compositionend", onCompositionEnd);
      scheduleMeasure(true);

      return {
        update(view, prevState) {
          if (view.composing) return;
          if (seenVersion !== liveConfig.version) {
            seenVersion = liveConfig.version;
            scheduleMeasure(true);
            return;
          }
          if (!view.state.doc.eq(prevState.doc)) {
            scheduleMeasure(false);
          }
        },
        destroy() {
          observer.disconnect();
          editorView.dom.removeEventListener("compositionend", onCompositionEnd);
          if (debounceTimer !== null) window.clearTimeout(debounceTimer);
          if (rafId !== null) cancelAnimationFrame(rafId);
        },
      };
    },
  });
}

function recomputePageBreaks(
  view: EditorView,
  options: A4PaginationOptions,
  heightCache: Map<number, number>,
  force: boolean
): number | null {
  if (view.composing || view.dom.offsetParent === null) {
    return null;
  }
  const { doc } = view.state;
  const zoom = currentZoomFactor();

  let dirty = force || heightCache.size !== doc.childCount;
  const measuredHeights: { offset: number; height: number; nodeName: string; dom: HTMLElement }[] = [];

  doc.forEach((node, offset) => {
    const dom = view.nodeDOM(offset);
    if (!(dom instanceof HTMLElement)) return;
    const h = dom.getBoundingClientRect().height / zoom;
    const prev = heightCache.get(offset);
    if (prev === undefined || Math.abs(h - prev) > DIRTY_HEIGHT_THRESHOLD_PX) {
      dirty = true;
    }
    measuredHeights.push({ offset, height: h, nodeName: node.type.name, dom });
  });

  if (!dirty) {
    return null;
  }

  heightCache.clear();
  for (const item of measuredHeights) {
    heightCache.set(item.offset, item.height);
  }

  const breaks: BreakPoint[] = [];
  let accHeight = 0;
  let pageNumber = 1;
  const maxPageH = Math.max(200, options.pageContentHeightPx);

  for (const item of measuredHeights) {
    if (item.nodeName === "page_break") {
      breaks.push({ pos: item.offset + 1, prevPage: pageNumber, headerHtml: null });
      pageNumber += 1;
      accHeight = 0;
      continue;
    }

    if (item.nodeName === "table" && accHeight + item.height > maxPageH) {
      const rows = Array.from(item.dom.querySelectorAll("tr"));
      const headerHtml = rows[0]?.classList.contains("lmdoc-tr-header")
        ? rows[0].outerHTML
        : null;

      if (accHeight > 0 && item.height <= maxPageH) {
        breaks.push({ pos: item.offset, prevPage: pageNumber, headerHtml: null });
        pageNumber += 1;
        accHeight = item.height;
      } else {
        const extraPages = Math.max(1, Math.floor((accHeight + item.height) / maxPageH));
        if (accHeight > 0) {
          breaks.push({ pos: item.offset, prevPage: pageNumber, headerHtml });
        }
        pageNumber += extraPages;
        accHeight = (accHeight + item.height) % maxPageH;
      }
      continue;
    }

    if (accHeight > 0 && accHeight + item.height > maxPageH) {
      breaks.push({ pos: item.offset, prevPage: pageNumber, headerHtml: null });
      pageNumber += 1;
      accHeight = item.height;
    } else {
      accHeight += item.height;
    }
  }

  const totalPages = pageNumber;
  const headerText = options.headerText ?? "";
  const decorations: Decoration[] = [
    // Page 1 top header/margin band matching Word's top margin space
    Decoration.widget(
      0,
      () => buildFirstPageHeader(headerText),
      { side: -1, ignoreSelection: true }
    ),
    ...breaks.map((bp) => {
      const pageIdx = bp.prevPage;
      const hdrHtml = bp.headerHtml;
      return Decoration.widget(
        bp.pos,
        () => buildPageGapWidget(pageIdx, totalPages, headerText, hdrHtml),
        { side: -1, ignoreSelection: true }
      );
    }),
  ];

  // Consistent final-page footer positioned in the bottom margin area
  decorations.push(
    Decoration.widget(
      doc.content.size,
      () => buildLastPageFooter(totalPages),
      { side: 1, ignoreSelection: true }
    )
  );

  const decoSet = DecorationSet.create(doc, decorations);
  view.dispatch(view.state.tr.setMeta(paginationKey, decoSet));
  return totalPages;
}

function buildFirstPageHeader(headerText: string): HTMLElement {
  const header = document.createElement("div");
  header.className = headerText.trim()
    ? "lmdoc-page-break-widget lmdoc-first-page-header"
    : "lmdoc-page-break-widget lmdoc-first-page-header is-empty";
  header.contentEditable = "false";
  const inner = document.createElement("div");
  inner.className = "lmdoc-page-header-inner";
  inner.textContent = headerText.trim();
  header.appendChild(inner);
  return header;
}

function buildPageGapWidget(
  pageNum: number,
  totalPages: number,
  headerText: string,
  clonedHeaderRowHtml: string | null
): HTMLElement {
  const wrapper = document.createElement("div");
  wrapper.className = "lmdoc-page-break-widget";
  wrapper.contentEditable = "false";

  const footer = document.createElement("div");
  footer.className = "lmdoc-page-footer";
  const footerInner = document.createElement("div");
  footerInner.className = "lmdoc-page-footer-inner";
  footerInner.textContent = t(`— 第 ${pageNum} 页 / 共 ${totalPages} 页 —`, `— Page ${pageNum} of ${totalPages} —`);
  footer.appendChild(footerInner);

  const gap = document.createElement("div");
  gap.className = "lmdoc-page-gap";

  // Always render the next page's top margin / header band so every page has Word-exact top spacing
  const header = document.createElement("div");
  header.className = headerText.trim() ? "lmdoc-page-header" : "lmdoc-page-header is-empty";
  const headerInner = document.createElement("div");
  headerInner.className = "lmdoc-page-header-inner";
  headerInner.textContent = headerText.trim();
  header.appendChild(headerInner);

  wrapper.append(footer, gap, header);

  if (clonedHeaderRowHtml) {
    const repeatBox = document.createElement("div");
    repeatBox.className = "lmdoc-repeat-table-header";
    repeatBox.innerHTML = `<table class="lmdoc-table"><tbody>${clonedHeaderRowHtml}</tbody></table>`;
    wrapper.appendChild(repeatBox);
  }

  return wrapper;
}

function buildLastPageFooter(totalPages: number): HTMLElement {
  const footer = document.createElement("div");
  footer.className = "lmdoc-page-break-widget lmdoc-last-page-footer";
  footer.contentEditable = "false";
  const footerInner = document.createElement("div");
  footerInner.className = "lmdoc-page-footer-inner";
  footerInner.textContent = t(`— 第 ${totalPages} 页 / 共 ${totalPages} 页 —`, `— Page ${totalPages} of ${totalPages} —`);
  footer.appendChild(footerInner);
  return footer;
}
