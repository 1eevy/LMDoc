import assert from "node:assert/strict";
import test from "node:test";
import { EditorState } from "prosemirror-state";
import { astToProseMirrorDoc } from "../src/astBridge.ts";
import {
  computeHeadingNumbers,
  createHeadingNumberingPlugin,
  shouldSkipHeadingNumbering,
} from "../src/plugins/headingNumbering.ts";
import type { NumberingFormat } from "../src/ui/themeManager.ts";

const DECIMAL_ALL: NumberingFormat[] = ["decimal", "decimal", "decimal", "decimal"];
const CHINESE_ALL: NumberingFormat[] = [
  "chinese_section",
  "chinese_section",
  "chinese_section",
  "chinese_section",
];
const TECH_REPORT: NumberingFormat[] = ["decimal", "decimal", "decimal", "none"];

test("H2-root documents shift hierarchy so numbering starts at 1 instead of 0.1", () => {
  const prefixes = computeHeadingNumbers(
    [
      { level: 2, text: "引言" },
      { level: 3, text: "研究背景" },
      { level: 3, text: "本文贡献" },
      { level: 2, text: "实验结果" },
    ],
    DECIMAL_ALL
  );
  assert.deepEqual(prefixes, ["1 ", "1.1 ", "1.2 ", "2 "]);
});

test("H2-root documents with chinese_section start at 一、 instead of （一）", () => {
  const prefixes = computeHeadingNumbers(
    [
      { level: 2, text: "总体目标" },
      { level: 3, text: "阶段任务" },
      { level: 2, text: "保障措施" },
    ],
    CHINESE_ALL
  );
  assert.deepEqual(prefixes, ["一、", "（一）", "二、"]);
});

test("Skipped heading levels (H1 -> H3) clamp intermediate zeros instead of emitting 1.0.1", () => {
  const prefixes = computeHeadingNumbers(
    [
      { level: 1, text: "绪论" },
      { level: 3, text: "细节一" },
      { level: 3, text: "细节二" },
    ],
    DECIMAL_ALL
  );
  assert.deepEqual(prefixes, ["1 ", "1.1.1 ", "1.1.2 "]);
});

test("Per-level numbering_format is respected (tech_report H4 has no numbering)", () => {
  const prefixes = computeHeadingNumbers(
    [
      { level: 1, text: "架构设计" },
      { level: 2, text: "核心模块" },
      { level: 3, text: "清洗管线" },
      { level: 4, text: "实现细节" },
    ],
    TECH_REPORT
  );
  assert.deepEqual(prefixes, ["1 ", "1.1 ", "1.1.1 ", ""]);
});

test("Empty headings and explicitly prefixed headings are skipped without incrementing counters", () => {
  const prefixes = computeHeadingNumbers(
    [
      { level: 2, text: "   " },
      { level: 2, text: "定义与背景" },
      { level: 2, text: "1.1 已有编号标题" },
      { level: 2, text: "第一章 绪论" },
      { level: 2, text: "公理一：能量守恒" },
      { level: 2, text: "Step 1: Setup" },
      { level: 2, text: "Appendix A: Proofs" },
      { level: 2, text: "问题分析" },
    ],
    DECIMAL_ALL
  );
  assert.deepEqual(prefixes, ["", "1 ", "", "", "", "", "", "2 "]);
});

test("shouldSkipHeadingNumbering avoids false positives on normal CJK/English headings", () => {
  assert.equal(shouldSkipHeadingNumbering("定义与符号"), false);
  assert.equal(shouldSkipHeadingNumbering("问题分析"), false);
  assert.equal(shouldSkipHeadingNumbering("方法与步骤"), false);
  assert.equal(shouldSkipHeadingNumbering("Introduction"), false);
  assert.equal(shouldSkipHeadingNumbering("Implementation Details"), false);

  assert.equal(shouldSkipHeadingNumbering("1. 引言"), true);
  assert.equal(shouldSkipHeadingNumbering("2.3.1 细节"), true);
  assert.equal(shouldSkipHeadingNumbering("（一）总体要求"), true);
  assert.equal(shouldSkipHeadingNumbering("一、基本原则"), true);
  assert.equal(shouldSkipHeadingNumbering("定理 2：收敛性"), true);
  assert.equal(shouldSkipHeadingNumbering("Theorem 1.2: Stability"), true);
  assert.equal(shouldSkipHeadingNumbering("II. Related Work"), true);
});

test("ProseMirror plugin only decorates top-level headings and ignores nested headings inside blockquotes/callouts", () => {
  const pmDoc = astToProseMirrorDoc({
    type: "doc",
    content: [
      { type: "heading", level: 2, content: [{ type: "text", text: "引言" }] },
      {
        type: "blockquote",
        content: [
          { type: "heading", level: 2, content: [{ type: "text", text: "引用内小标题" }] },
        ],
      },
      {
        type: "callout",
        kind: "note",
        title: "说明",
        content: [
          { type: "heading", level: 2, content: [{ type: "text", text: "提示块内小标题" }] },
        ],
      },
      { type: "heading", level: 2, content: [{ type: "text", text: "结论" }] },
    ],
  });

  const plugin = createHeadingNumberingPlugin(DECIMAL_ALL);
  const state = EditorState.create({ doc: pmDoc, plugins: [plugin] });
  const decos = plugin.getState(state);
  assert.ok(decos, "plugin state should return a DecorationSet");

  const found = decos.find();
  assert.equal(found.length, 2, "only the 2 top-level headings should receive decorations");
  assert.equal((found[0] as unknown as { type: { attrs: Record<string, string> } }).type.attrs["data-heading-num"], "1 ");
  assert.equal((found[1] as unknown as { type: { attrs: Record<string, string> } }).type.attrs["data-heading-num"], "2 ");
});
