import { TextSelection } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { onLocaleChange, t } from "../i18n";
import type { EditorMode } from "./menubar";

interface MatchRange {
  from: number;
  to: number;
}

export interface FindReplaceController {
  open: (withReplace?: boolean) => void;
  close: () => void;
  isOpen: () => boolean;
}

/**
 * Mounts a lightweight, non-blocking floating Find & Replace bar (`⌘/Ctrl+F`, `⌘/Ctrl+H`)
 * supporting both WYSIWYG ProseMirror mode (with undoable transactions) and Markdown textarea mode.
 */
export function mountFindReplace(
  view: EditorView,
  getMode: () => EditorMode,
  getMdTextarea: () => HTMLTextAreaElement | null
): FindReplaceController {
  const bar = document.createElement("div");
  bar.id = "lmdoc-find-bar";
  bar.className = "lmdoc-find-bar";
  bar.style.display = "none";

  bar.innerHTML = `
    <div class="lmdoc-find-row">
      <input type="text" class="lmdoc-find-input" id="lmdoc-find-query" />
      <span class="lmdoc-find-count" id="lmdoc-find-count">0 / 0</span>
      <button type="button" class="lmdoc-btn lmdoc-btn-xs" id="lmdoc-find-case">Aa</button>
      <button type="button" class="lmdoc-btn lmdoc-btn-xs" id="lmdoc-find-prev">↑</button>
      <button type="button" class="lmdoc-btn lmdoc-btn-xs" id="lmdoc-find-next">↓</button>
      <button type="button" class="lmdoc-btn lmdoc-btn-xs" id="lmdoc-find-close">×</button>
    </div>
    <div class="lmdoc-find-row lmdoc-replace-row" id="lmdoc-replace-row">
      <input type="text" class="lmdoc-find-input" id="lmdoc-replace-input" />
      <button type="button" class="lmdoc-btn lmdoc-btn-xs" id="lmdoc-replace-one"></button>
      <button type="button" class="lmdoc-btn lmdoc-btn-xs" id="lmdoc-replace-all"></button>
    </div>
  `;
  document.body.appendChild(bar);

  const queryInput = bar.querySelector<HTMLInputElement>("#lmdoc-find-query")!;
  const replaceInput = bar.querySelector<HTMLInputElement>("#lmdoc-replace-input")!;
  const replaceRow = bar.querySelector<HTMLElement>("#lmdoc-replace-row")!;
  const countEl = bar.querySelector<HTMLElement>("#lmdoc-find-count")!;
  const caseBtn = bar.querySelector<HTMLButtonElement>("#lmdoc-find-case")!;
  const prevBtn = bar.querySelector<HTMLButtonElement>("#lmdoc-find-prev")!;
  const nextBtn = bar.querySelector<HTMLButtonElement>("#lmdoc-find-next")!;
  const closeBtn = bar.querySelector<HTMLButtonElement>("#lmdoc-find-close")!;
  const replaceOneBtn = bar.querySelector<HTMLButtonElement>("#lmdoc-replace-one")!;
  const replaceAllBtn = bar.querySelector<HTMLButtonElement>("#lmdoc-replace-all")!;

  const syncLabels = () => {
    queryInput.placeholder = t("查找内容…", "Find…");
    replaceInput.placeholder = t("替换为…", "Replace with…");
    caseBtn.title = t("区分大小写", "Match Case");
    prevBtn.title = t("上一处 (Shift+Enter)", "Previous Match (Shift+Enter)");
    nextBtn.title = t("下一处 (Enter)", "Next Match (Enter)");
    closeBtn.title = t("关闭 (Esc)", "Close (Esc)");
    replaceOneBtn.textContent = t("替换", "Replace");
    replaceAllBtn.textContent = t("全部替换", "Replace All");
  };
  syncLabels();
  onLocaleChange(syncLabels);

  let caseSensitive = false;
  let matches: MatchRange[] = [];
  let activeIndex = -1;

  function findMatchesInProseMirror(query: string): MatchRange[] {
    if (!query) return [];
    const needle = caseSensitive ? query : query.toLowerCase();
    const results: MatchRange[] = [];

    // Scan per-textblock so queries spanning inline marks (e.g. **重要**内容) match seamlessly,
    // while inserting an object-replacement sentinel (\uFFFC) for inline atom nodes (e.g. math)
    // so matches never falsely bridge across formulas or hard breaks.
    view.state.doc.descendants((node, pos) => {
      if (!node.isTextblock) return true;

      interface TextSeg {
        textStart: number;
        textEnd: number;
        pmStart: number;
      }
      const segs: TextSeg[] = [];
      let combined = "";
      let childPos = pos + 1;

      node.forEach((child) => {
        if (child.isText && child.text) {
          const textStart = combined.length;
          combined += child.text;
          segs.push({ textStart, textEnd: combined.length, pmStart: childPos });
        } else {
          combined += "\uFFFC";
        }
        childPos += child.nodeSize;
      });

      if (!combined) return false;
      const hay = caseSensitive ? combined : combined.toLowerCase();
      const mapOffsetToPm = (offset: number, isEnd: boolean): number | null => {
        for (const seg of segs) {
          if (
            isEnd
              ? offset > seg.textStart && offset <= seg.textEnd
              : offset >= seg.textStart && offset < seg.textEnd
          ) {
            return seg.pmStart + (offset - seg.textStart);
          }
        }
        return null;
      };

      let idx = 0;
      while ((idx = hay.indexOf(needle, idx)) !== -1) {
        const pmFrom = mapOffsetToPm(idx, false);
        const pmTo = mapOffsetToPm(idx + query.length, true);
        if (pmFrom !== null && pmTo !== null && pmTo > pmFrom) {
          results.push({ from: pmFrom, to: pmTo });
        }
        idx += Math.max(1, query.length);
      }
      return false;
    });
    return results;
  }

  function findMatchesInMarkdown(query: string): MatchRange[] {
    const ta = getMdTextarea();
    if (!ta || !query) return [];
    const hay = caseSensitive ? ta.value : ta.value.toLowerCase();
    const needle = caseSensitive ? query : query.toLowerCase();
    const results: MatchRange[] = [];
    let idx = 0;
    while ((idx = hay.indexOf(needle, idx)) !== -1) {
      results.push({ from: idx, to: idx + query.length });
      idx += Math.max(1, query.length);
    }
    return results;
  }

  function updateCount(): void {
    if (matches.length === 0) {
      countEl.textContent = "0 / 0";
    } else {
      countEl.textContent = `${activeIndex + 1} / ${matches.length}`;
    }
  }

  function selectMatch(idx: number): void {
    if (matches.length === 0) {
      activeIndex = -1;
      updateCount();
      return;
    }
    activeIndex = ((idx % matches.length) + matches.length) % matches.length;
    const m = matches[activeIndex];
    if (getMode() === "markdown") {
      const ta = getMdTextarea();
      if (ta) {
        if (m.from < 0 || m.to > ta.value.length || m.from > m.to) {
          recompute(false);
          if (matches.length === 0) return;
          const fresh = matches[Math.min(activeIndex, matches.length - 1)];
          ta.focus();
          ta.setSelectionRange(fresh.from, fresh.to);
        } else {
          ta.focus();
          ta.setSelectionRange(m.from, m.to);
        }
      }
    } else {
      const maxPos = view.state.doc.content.size;
      if (m.from < 0 || m.to > maxPos || m.from > m.to) {
        recompute(false);
        if (matches.length === 0) return;
        const fresh = matches[Math.min(activeIndex, matches.length - 1)];
        const tr = view.state.tr
          .setSelection(TextSelection.create(view.state.doc, fresh.from, fresh.to))
          .scrollIntoView();
        view.dispatch(tr);
      } else {
        const tr = view.state.tr
          .setSelection(TextSelection.create(view.state.doc, m.from, m.to))
          .scrollIntoView();
        view.dispatch(tr);
      }
    }
    updateCount();
  }

  function recompute(jumpToFirst = true): void {
    const q = queryInput.value;
    matches = getMode() === "markdown" ? findMatchesInMarkdown(q) : findMatchesInProseMirror(q);
    if (matches.length === 0) {
      activeIndex = -1;
      updateCount();
    } else if (jumpToFirst) {
      selectMatch(0);
    } else {
      activeIndex = Math.max(0, Math.min(activeIndex, matches.length - 1));
      updateCount();
    }
  }

  function replaceCurrent(): void {
    const q = queryInput.value;
    if (!q) return;
    if (matches.length === 0 || activeIndex < 0) {
      recompute(false);
      if (matches.length === 0) return;
    }
    let m = matches[Math.min(activeIndex, matches.length - 1)];
    const rep = replaceInput.value;
    if (getMode() === "markdown") {
      const ta = getMdTextarea();
      if (!ta) return;
      const curSlice = ta.value.slice(m.from, m.to);
      const stillMatches = caseSensitive
        ? curSlice === q
        : curSlice.toLowerCase() === q.toLowerCase();
      if (m.to > ta.value.length || !stillMatches) {
        recompute(false);
        if (matches.length === 0) return;
        m = matches[Math.min(activeIndex, matches.length - 1)];
      }
      ta.focus();
      ta.setSelectionRange(m.from, m.to);
      if (!document.execCommand("insertText", false, rep)) {
        ta.setRangeText(rep, m.from, m.to, "end");
        ta.dispatchEvent(new Event("input", { bubbles: true }));
      }
      recompute(false);
      if (matches.length > 0) selectMatch(activeIndex);
    } else {
      const maxPos = view.state.doc.content.size;
      const validBounds = m.from >= 0 && m.to <= maxPos && m.from <= m.to;
      const curSlice = validBounds ? view.state.doc.textBetween(m.from, m.to, "") : "";
      const stillMatches = caseSensitive
        ? curSlice === q
        : curSlice.toLowerCase() === q.toLowerCase();
      if (!validBounds || !stillMatches) {
        recompute(false);
        if (matches.length === 0) return;
        m = matches[Math.min(activeIndex, matches.length - 1)];
      }
      const tr = view.state.tr.insertText(rep, m.from, m.to).scrollIntoView();
      view.dispatch(tr);
      recompute(false);
      if (matches.length > 0) selectMatch(activeIndex);
    }
  }

  function replaceAll(): void {
    const q = queryInput.value;
    if (!q) return;
    const rep = replaceInput.value;
    if (getMode() === "markdown") {
      const ta = getMdTextarea();
      if (!ta) return;
      const list = findMatchesInMarkdown(q);
      if (list.length === 0) return;
      let val = ta.value;
      for (let i = list.length - 1; i >= 0; i--) {
        val = val.slice(0, list[i].from) + rep + val.slice(list[i].to);
      }
      ta.focus();
      ta.setSelectionRange(0, ta.value.length);
      if (!document.execCommand("insertText", false, val)) {
        ta.value = val;
        ta.dispatchEvent(new Event("input", { bubbles: true }));
      }
      recompute(false);
    } else {
      const list = findMatchesInProseMirror(q);
      if (list.length === 0) return;
      let tr = view.state.tr;
      for (let i = list.length - 1; i >= 0; i--) {
        tr = tr.insertText(rep, list[i].from, list[i].to);
      }
      view.dispatch(tr.scrollIntoView());
      recompute(false);
    }
  }

  queryInput.addEventListener("input", () => recompute(true));
  queryInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (matches.length === 0) {
        recompute(true);
      } else {
        selectMatch(activeIndex + (e.shiftKey ? -1 : 1));
      }
    } else if (e.key === "Escape") {
      close();
    }
  });
  replaceInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      replaceCurrent();
    } else if (e.key === "Escape") {
      close();
    }
  });

  caseBtn.onclick = () => {
    caseSensitive = !caseSensitive;
    caseBtn.classList.toggle("is-active", caseSensitive);
    recompute(true);
  };
  prevBtn.onclick = () => selectMatch(activeIndex - 1);
  nextBtn.onclick = () => selectMatch(activeIndex + 1);
  replaceOneBtn.onclick = replaceCurrent;
  replaceAllBtn.onclick = replaceAll;
  closeBtn.onclick = () => close();

  function open(withReplace = false): void {
    bar.style.display = "flex";
    replaceRow.style.display = withReplace ? "flex" : "none";
    // Pre-fill from current selection if non-empty and single-line
    if (getMode() === "wysiwyg" && !view.state.selection.empty) {
      const sel = view.state.doc.textBetween(
        view.state.selection.from,
        view.state.selection.to,
        " "
      );
      if (sel.trim() && sel.length <= 60) {
        queryInput.value = sel;
      }
    } else if (getMode() === "markdown") {
      const ta = getMdTextarea();
      if (ta && ta.selectionStart !== ta.selectionEnd) {
        const sel = ta.value.slice(ta.selectionStart, ta.selectionEnd);
        if (sel.trim() && !sel.includes("\n") && sel.length <= 60) {
          queryInput.value = sel;
        }
      }
    }
    queryInput.focus();
    queryInput.select();
    if (queryInput.value) recompute(true);
  }

  function close(): void {
    bar.style.display = "none";
    if (getMode() === "wysiwyg") {
      view.focus();
    } else {
      getMdTextarea()?.focus();
    }
  }

  return {
    open,
    close,
    isOpen: () => bar.style.display !== "none",
  };
}
