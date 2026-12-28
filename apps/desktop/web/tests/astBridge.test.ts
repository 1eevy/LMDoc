import assert from "node:assert/strict";
import test from "node:test";
import { DEMO_AST, astToProseMirrorDoc, proseMirrorDocToAst } from "../src/astBridge.ts";
import { astToMarkdown } from "../src/exporters.ts";
import { lmdocSchema } from "../src/schema.ts";

test("DEMO_AST roundtrips losslessly through ProseMirror and back to Semantic AST", () => {
  const pmDoc = astToProseMirrorDoc(DEMO_AST);
  const back = proseMirrorDocToAst(pmDoc, DEMO_AST.meta);

  assert.equal(back.type, "doc");
  assert.deepEqual(back.meta, DEMO_AST.meta);
  assert.equal(back.content.length, DEMO_AST.content.length);

  // Verify math_block, callout, table caption & Mermaid figure survive intact
  assert.equal(back.content[2].type, "math_block");
  assert.equal(back.content[2].latex, DEMO_AST.content[2].latex);

  assert.equal(back.content[3].type, "callout");
  assert.equal(back.content[3].kind, "tip");
  assert.equal(back.content[3].title, "实时闭环提示");

  const table = back.content.find((b) => b.type === "table");
  assert.ok(table, "table block must exist");
  assert.equal(table.caption, "表 1：LMDoc 与传统导出方案对比");
  assert.equal(table.rows.length, 3);
  assert.equal(table.rows[0].is_header, true);

  const fig = back.content.find((b) => b.type === "figure");
  assert.ok(fig, "figure block must exist");
  assert.equal(fig.diagram_kind, "mermaid");
  assert.ok(String(fig.diagram_source).includes("graph LR"));
});

test("table cell containing nested bullet list flattens recursively without dropping text", () => {
  const nestedList = lmdocSchema.nodes.bullet_list.create(null, [
    lmdocSchema.nodes.list_item.create(null, [
      lmdocSchema.nodes.paragraph.create(null, lmdocSchema.text("要点一")),
    ]),
    lmdocSchema.nodes.list_item.create(null, [
      lmdocSchema.nodes.paragraph.create(null, lmdocSchema.text("要点二")),
    ]),
  ]);

  const table = lmdocSchema.nodes.table.create({ caption: "嵌套列表测试表" }, [
    lmdocSchema.nodes.table_row.create({ is_header: false }, [
      lmdocSchema.nodes.table_cell.create({ colspan: 1, rowspan: 1, align: "left" }, [nestedList]),
    ]),
  ]);

  const doc = lmdocSchema.nodes.doc.create(null, [table]);
  const ast = proseMirrorDocToAst(doc);
  const cellInlines = ast.content[0].rows[0].cells[0].content as { type: string; text?: string }[];
  const joined = cellInlines.map((n) => n.text ?? "\n").join("");

  assert.ok(joined.includes("要点一"), `expected 要点一 in "${joined}"`);
  assert.ok(joined.includes("要点二"), `expected 要点二 in "${joined}"`);
});

test("astToMarkdown wraps code mark innermost before bold/link marks", () => {
  const md = astToMarkdown({
    type: "doc",
    meta: {},
    content: [
      {
        type: "paragraph",
        content: [
          {
            type: "text",
            text: "SELL-32",
            marks: [{ type: "bold" }, { type: "code" }],
          },
          { type: "text", text: " / ", marks: [] },
          {
            type: "text",
            text: "uint4",
            marks: [{ type: "link", href: "https://example.org" }, { type: "bold" }, { type: "code" }],
          },
        ],
      },
    ],
  });
  assert.ok(md.includes("**`SELL-32`**"), `expected **\`SELL-32\`**, got: ${md}`);
  assert.ok(!md.includes("`**SELL-32**`"), `must not emit literal ** inside backticks: ${md}`);
  assert.ok(md.includes("[**`uint4`**](https://example.org)"), `expected link around bold code, got: ${md}`);
});
