import type { Node as PMNode } from "prosemirror-model";
import { Plugin } from "prosemirror-state";
import {
  TableView,
  addColumnAfter,
  addRowAfter,
  columnResizing,
  deleteColumn,
  deleteRow,
  deleteTable,
  isInTable,
  mergeCells,
  setCellAttr,
  splitCell,
  tableEditing,
  toggleHeaderRow,
} from "prosemirror-tables";
import type { EditorView, ViewMutationRecord } from "prosemirror-view";
import { onLocaleChange, t } from "../i18n";
import { openInputModal } from "../ui/inputModal";

/**
 * Extends prosemirror-tables' `TableView` so `.lmdoc-table` and `data-caption`
 * are preserved on the live `<table>` DOM element (default `TableView` omits them).
 */
class LmDocTableView extends TableView {
  private rafId: number | null = null;

  constructor(node: PMNode, cellMinWidth: number) {
    super(node, cellMinWidth);
    this.table.classList.add("lmdoc-table");
    this.syncCaption(node);
    this.syncLayout(node);
  }

  override update(node: PMNode): boolean {
    const updated = super.update(node);
    if (updated) {
      this.table.classList.add("lmdoc-table");
      this.syncCaption(node);
      this.syncLayout(node);
    }
    return updated;
  }

  destroy(): void {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  override ignoreMutation(record: ViewMutationRecord): boolean {
    if (
      record.type === "attributes" &&
      record.target === this.table &&
      (record.attributeName === "class" ||
        record.attributeName === "data-cols" ||
        record.attributeName === "data-caption")
    ) {
      return true;
    }
    return super.ignoreMutation(record);
  }

  private syncCaption(node: PMNode): void {
    const caption = String(node.attrs.caption ?? "").trim();
    if (caption) {
      this.table.setAttribute("data-caption", caption);
    } else {
      this.table.removeAttribute("data-caption");
    }
  }

  /**
   * Prevents prosemirror-tables' default `N * 100px` inline `minWidth` from overflowing
   * the A4 printable width (146.6mm ≈ 554px). Tables without user-dragged column widths
   * always fit 100% of the page width, automatically falling back to `table-layout: fixed`
   * if unbreakable cell content would otherwise trigger a horizontal scrollbar.
   */
  private syncLayout(node: PMNode): void {
    const firstRow = node.firstChild;
    let colCount = 0;
    let hasExplicitColwidth = false;

    if (firstRow) {
      for (let i = 0; i < firstRow.childCount; i++) {
        const cell = firstRow.child(i);
        const colspan = Number(cell.attrs.colspan ?? 1) || 1;
        colCount += colspan;
        const cw = cell.attrs.colwidth as number[] | null | undefined;
        if (Array.isArray(cw) && cw.some((w) => typeof w === "number" && w > 0)) {
          hasExplicitColwidth = true;
        }
      }
    }

    if (colCount > 0) {
      this.table.setAttribute("data-cols", String(colCount));
    } else {
      this.table.removeAttribute("data-cols");
    }

    // Never let prosemirror-tables force a `min-width` wider than the A4 content area
    this.table.style.minWidth = "";

    if (!hasExplicitColwidth) {
      this.table.style.width = "100%";
      this.table.classList.remove("lmdoc-table-fixed");

      if (this.rafId !== null) {
        cancelAnimationFrame(this.rafId);
      }
      this.rafId = requestAnimationFrame(() => {
        this.rafId = null;
        if (!this.dom.isConnected) return;
        const avail = this.dom.clientWidth;
        if (avail > 0 && this.table.scrollWidth > avail + 1) {
          this.table.classList.add("lmdoc-table-fixed");
        }
      });
    }
  }
}

function editTableCaption(view: EditorView): void {
  const { $from } = view.state.selection;
  for (let d = $from.depth; d > 0; d--) {
    const node = $from.node(d);
    if (node.type.name === "table") {
      const pos = $from.before(d);
      const current = String(node.attrs.caption ?? "");
      openInputModal({
        title: t("编辑表注（留空可清除）", "Edit Table Caption (leave empty to clear)"),
        placeholder: t("例如：表 1：实验参数对比", "e.g., Table 1: Experimental Comparison"),
        initialValue: current,
        onConfirm: (next) => {
          const latest = view.state.doc.nodeAt(pos);
          if (!latest || latest.type.name !== "table") return;
          const tr = view.state.tr.setNodeMarkup(pos, undefined, {
            ...latest.attrs,
            caption: next.trim() || null,
          });
          view.dispatch(tr);
          view.focus();
        },
        onCancel: () => view.focus(),
      });
      return;
    }
  }
}

/**
 * Returns the complete ProseMirror table plugin suite:
 * - `columnResizing({ View: LmDocTableView, cellMinWidth: 24, defaultCellMinWidth: 32 })`
 *   for drag-to-resize column widths + responsive A4 page-fit without horizontal overflow
 * - `tableEditing()` for cell range selection & keyboard navigation
 * - Floating table action bar shown whenever the selection enters a table
 */
export function createTablePlugins(): Plugin[] {
  return [
    columnResizing({
      View: LmDocTableView,
      cellMinWidth: 24,
      defaultCellMinWidth: 32,
    }),
    tableEditing(),
    createFloatingTableToolbarPlugin(),
  ];
}

function createFloatingTableToolbarPlugin(): Plugin {
  return new Plugin({
    view(editorView) {
      const bar = document.createElement("div");
      bar.className = "lmdoc-table-floating-bar";
      bar.style.display = "none";

      const renderButtons = () => {
        bar.innerHTML = "";
        const buttons: [string, string, (v: EditorView) => void][] = [
          [t("+ 行", "+ Row"), t("在下方插入行", "Insert row below"), (v) => addRowAfter(v.state, v.dispatch)],
          [t("+ 列", "+ Col"), t("在右侧插入列", "Insert column right"), (v) => addColumnAfter(v.state, v.dispatch)],
          [t("删行", "Del Row"), t("删除当前行", "Delete current row"), (v) => deleteRow(v.state, v.dispatch)],
          [t("删列", "Del Col"), t("删除当前列", "Delete current column"), (v) => deleteColumn(v.state, v.dispatch)],
          [t("合并", "Merge"), t("合并选中单元格", "Merge selected cells"), (v) => mergeCells(v.state, v.dispatch)],
          [t("拆分", "Split"), t("拆分当前单元格", "Split current cell"), (v) => splitCell(v.state, v.dispatch)],
          [t("左", "L"), t("单元格左对齐", "Align left"), (v) => setCellAttr("align", "left")(v.state, v.dispatch)],
          [t("中", "C"), t("单元格居中对齐", "Align center"), (v) => setCellAttr("align", "center")(v.state, v.dispatch)],
          [t("右", "R"), t("单元格右对齐", "Align right"), (v) => setCellAttr("align", "right")(v.state, v.dispatch)],
          [t("表头", "Header"), t("切换表头行", "Toggle header row"), (v) => toggleHeaderRow(v.state, v.dispatch)],
          [t("表注", "Caption"), t("编辑表注", "Edit table caption"), editTableCaption],
          [t("删表", "Del Table"), t("删除整个表格", "Delete table"), (v) => deleteTable(v.state, v.dispatch)],
        ];

        for (const [label, title, action] of buttons) {
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = "lmdoc-btn lmdoc-btn-xs";
          btn.textContent = label;
          btn.title = title;
          btn.onmousedown = (e) => {
            e.preventDefault();
            action(editorView);
            editorView.focus();
          };
          bar.appendChild(btn);
        }
      };
      renderButtons();
      const unsubLocale = onLocaleChange(renderButtons);

      document.body.appendChild(bar);

      const syncPosition = (view: EditorView) => {
        if (!isInTable(view.state) || view.dom.offsetParent === null) {
          bar.style.display = "none";
          return;
        }
        const coords = view.coordsAtPos(view.state.selection.from);
        const canvas = document.getElementById("canvas");
        if (canvas) {
          const rect = canvas.getBoundingClientRect();
          if (coords.bottom < rect.top || coords.top > rect.bottom) {
            bar.style.display = "none";
            return;
          }
        }
        bar.style.display = "flex";
        const barWidth = bar.offsetWidth || 420;
        bar.style.top = `${Math.max(84, coords.top - 42)}px`;
        bar.style.left = `${Math.max(16, Math.min(window.innerWidth - barWidth - 16, coords.left))}px`;
      };

      const canvasEl = document.getElementById("canvas");
      const onScrollOrResize = () => syncPosition(editorView);
      canvasEl?.addEventListener("scroll", onScrollOrResize, { passive: true });
      window.addEventListener("resize", onScrollOrResize, { passive: true });

      return {
        update(view) {
          syncPosition(view);
        },
        destroy() {
          unsubLocale();
          canvasEl?.removeEventListener("scroll", onScrollOrResize);
          window.removeEventListener("resize", onScrollOrResize);
          bar.remove();
        },
      };
    },
  });
}
