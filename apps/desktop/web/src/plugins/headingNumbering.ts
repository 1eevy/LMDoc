import type { Node as PMNode } from "prosemirror-model";
import { Plugin, PluginKey } from "prosemirror-state";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";
import type { NumberingFormat, ThemeSpec } from "../ui/themeManager";

export interface HeadingItem {
  level: number;
  text: string;
}

const headingNumberingKey = new PluginKey<DecorationSet>("lmdoc-heading-numbering");
const headingNumberingConfigKey = new PluginKey<NumberingFormat[]>("lmdoc-heading-numbering-config");

const EXPLICIT_PREFIX_PATTERNS: RegExp[] = [
  // Decimal / dotted numbering: "1. Intro", "1.1 Background", "2.3.1 Detail", "1) Step", "1、概述", "01 引言"
  /^\d+(?:\.\d+)*[.)、:：\s]/,
  /^\d+(?:\.\d+)+(?=$|\s|[\u4e00-\u9fff])/,
  // Parenthesized / circled numbers: "(1)", "（一）", "(a)", "①"
  /^[（(]\s*(?:\d+|[一二三四五六七八九十百千万零〇]+|[a-zA-Z])\s*[)）]/,
  /^[①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳]/,
  // Chinese numeral headings: "一、总则", "二：方法", "三. 讨论"
  /^[一二三四五六七八九十百千万零〇]+[、.．:：\s]/,
  // Chinese ordinal chapters/sections: "第一章", "第 2 节", "第三部分"
  /^第\s*(?:[一二三四五六七八九十百千万零〇]+|\d+)\s*[章节篇部条款项讲回步]/,
  // Chinese labeled academic/structural headings followed by a number/numeral/letter:
  // "公理一：", "定理 1：", "引理 2.1", "附录 A", "步骤 1", "阶段二"
  /^(?:附录|公理|定理|引理|命题|推论|定义|假设|例题?|步骤|阶段|专题|模块|任务|方案)\s*(?:\d+(?:\.\d+)*|[一二三四五六七八九十百千万零〇]+|[A-Za-z])(?:[\s:：.、)）]|$)/,
  // English chapter/section/theorem/step labels: "Chapter 1", "Step 2:", "Appendix A", "Theorem 1.2"
  /^(?:Chapter|Section|Part|Appendix|Step|Phase|Stage|Module|Task|Axiom|Theorem|Lemma|Proposition|Corollary|Definition|Remark|Example)\s+(?:\d+(?:\.\d+)*|[IVXLCDM]+|[A-Za-z])(?:[\s:：.、\-—]|$)/i,
  // Uppercase Roman numerals with delimiter: "I. Intro", "II. Methods", "IV) Results"
  /^(?:[IVX]{1,5})[.)、:：\s]/,
  // Uppercase letter outline: "A. Overview", "B) Details"
  /^[A-Z][.)、]\s+/,
];

/**
 * Returns true when a heading should NOT receive an automatic numbering prefix:
 * - Empty / whitespace-only headings (prevents phantom numbers on blank heading lines)
 * - Headings that already start with an explicit number or semantic ordinal label
 *   (prevents uneditable double-numbering like "1 1.1 引言" or "0.1 公理一：")
 */
export function shouldSkipHeadingNumbering(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed) return true;
  return EXPLICIT_PREFIX_PATTERNS.some((re) => re.test(trimmed));
}

/**
 * Extracts per-level [H1, H2, H3, H4] numbering formats from a ThemeSpec.
 */
export function extractHeadingFormats(spec: Pick<ThemeSpec, "headings">): NumberingFormat[] {
  const result: NumberingFormat[] = ["none", "none", "none", "none"];
  for (let i = 0; i < 4; i++) {
    const entry = spec.headings[i];
    if (entry?.numbering_format) {
      result[i] = entry.numbering_format;
    }
  }
  return result;
}

export function toChineseNumeral(n: number): string {
  const digits = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
  if (n >= 0 && n <= 9) return digits[n];
  if (n === 10) return "十";
  if (n >= 11 && n <= 19) return `十${digits[n - 10]}`;
  if (n >= 20 && n <= 99) {
    const tens = Math.floor(n / 10);
    const ones = n % 10;
    return ones === 0 ? `${digits[tens]}十` : `${digits[tens]}十${digits[ones]}`;
  }
  return String(n);
}

/**
 * Computes exact automatic heading prefixes for top-level document headings,
 * matching `crates/lmdoc-docx/src/document.rs` 1:1:
 * - Shifts hierarchy by `minHeadingLevel` across eligible headings (no `0.1` on H2-root docs).
 * - Clamps skipped intermediate levels with `Math.max(1, n)` (no `1.0.1` on H1 -> H3).
 * - Respects per-level `formats[level - 1]` (e.g. `tech_report` H4 = `none`).
 * - Skips empty headings and headings with existing explicit numbering/labels.
 */
export function computeHeadingNumbers(
  headings: HeadingItem[],
  formats: readonly NumberingFormat[]
): string[] {
  let minLevel = 4;
  let hasEligible = false;
  for (const h of headings) {
    if (shouldSkipHeadingNumbering(h.text)) continue;
    const lvl = Math.min(4, Math.max(1, Math.round(h.level || 1)));
    if (lvl < minLevel) minLevel = lvl;
    hasEligible = true;
  }
  if (!hasEligible) {
    return headings.map(() => "");
  }

  const shift = minLevel - 1;
  const counters = [0, 0, 0, 0];

  return headings.map((h) => {
    if (shouldSkipHeadingNumbering(h.text)) {
      return "";
    }
    const rawIdx = Math.min(4, Math.max(1, Math.round(h.level || 1))) - 1;
    const effIdx = Math.max(0, rawIdx - shift);
    counters[effIdx] += 1;
    for (let i = effIdx + 1; i < 4; i++) {
      counters[i] = 0;
    }

    const fmt = formats[rawIdx] ?? "none";
    if (fmt === "none") {
      return "";
    }
    if (fmt === "decimal") {
      const parts = counters.slice(0, effIdx + 1).map((n) => Math.max(1, n));
      return `${parts.join(".")} `;
    }
    if (fmt === "chinese_section") {
      const n = counters[effIdx];
      if (effIdx === 0) return `${toChineseNumeral(n)}、`;
      if (effIdx === 1) return `（${toChineseNumeral(n)}）`;
      if (effIdx === 2) return `${n}. `;
      return `（${n}）`;
    }
    return "";
  });
}

function buildHeadingDecorations(
  doc: PMNode,
  formats: readonly NumberingFormat[]
): DecorationSet {
  const entries: { pos: number; size: number; level: number; text: string }[] = [];

  // Only inspect top-level document headings (direct children of doc);
  // headings inside blockquotes, callouts, lists, or tables are never auto-numbered.
  doc.forEach((node, offset) => {
    if (node.type.name === "heading") {
      entries.push({
        pos: offset,
        size: node.nodeSize,
        level: Number(node.attrs.level ?? 1),
        text: node.textContent,
      });
    }
  });

  if (entries.length === 0) {
    return DecorationSet.empty;
  }

  const prefixes = computeHeadingNumbers(entries, formats);
  const decos: Decoration[] = [];
  for (let i = 0; i < entries.length; i++) {
    const prefix = prefixes[i];
    if (!prefix) continue;
    const { pos, size } = entries[i];
    decos.push(Decoration.node(pos, pos + size, { "data-heading-num": prefix }));
  }
  return DecorationSet.create(doc, decos);
}

/**
 * Triggers an immediate heading-numbering decoration recomputation (e.g. after switching ThemeSpec).
 */
export function refreshHeadingNumbering(
  view: EditorView,
  formats: NumberingFormat[]
): void {
  view.dispatch(view.state.tr.setMeta(headingNumberingConfigKey, formats));
}

/**
 * ProseMirror plugin that decorates top-level headings with exact `data-heading-num`
 * attributes computed synchronously from document structure and per-level ThemeSpec rules.
 */
export function createHeadingNumberingPlugin(
  initialFormats: NumberingFormat[]
): Plugin<DecorationSet> {
  let liveFormats: NumberingFormat[] = [...initialFormats];

  return new Plugin<DecorationSet>({
    key: headingNumberingKey,
    state: {
      init(_config, state) {
        return buildHeadingDecorations(state.doc, liveFormats);
      },
      apply(tr, old, _oldState, newState) {
        const nextFormats = tr.getMeta(headingNumberingConfigKey) as NumberingFormat[] | undefined;
        if (nextFormats) {
          liveFormats = [...nextFormats];
          return buildHeadingDecorations(newState.doc, liveFormats);
        }
        if (tr.docChanged) {
          return buildHeadingDecorations(newState.doc, liveFormats);
        }
        return old;
      },
    },
    props: {
      decorations(state) {
        return headingNumberingKey.getState(state);
      },
    },
  });
}
