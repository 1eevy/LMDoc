//! 5-stage Dirty-in, Clean-out pipeline for LLM-generated Markdown & Clipboard HTML.
//!
//! Stages execute as pure functions in strict order:
//! 1. Dual-track clipboard extraction (`text/html` + `text/plain`, KaTeX/MathJax recovery)
//! 2. Character & noise purification (ZWSP/BOM/NBSP, citations, AI pleasantries, emoji bullets)
//! 3. Syntax pre-repair (CJK bold boundaries, 4-delimiter math normalization, table fault tolerance)
//! 4. Resilient Markdown + HTML `<table>` parsing into `lmdoc-ast`
//! 5. Chinese semantic purification (heading number stripping, caption absorption, Mermaid conversion)

pub mod stage1_clipboard;
pub mod stage2_noise;
pub mod stage3_syntax;
pub mod stage4_parser;
pub mod stage5_semantics;

use lmdoc_ast::Document;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Toggleable cleaning policies exposed to both CLI flags and the desktop sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanOptions {
    /// Strip web search citation markers such as `【1†source】` or `[citation:1]`.
    pub strip_web_citations: bool,
    /// Remove leading/trailing conversational AI pleasantries ("好的，以下是...", "希望这对您有帮助！").
    pub strip_ai_pleasantries: bool,
    /// Convert emoji bullet prefixes (`✅ `, `🔹 `, `📌 `, `👉 `) into standard Markdown bullets.
    pub normalize_emoji_bullets: bool,
    /// Strip hardcoded numbering prefixes from headings (`1.1 `, `一、`, `（一）`) so ThemeSpec owns numbering.
    pub strip_heading_numbers: bool,
    /// Absorb short adjacent Chinese/English captions (`表 1：...`, `图 1：...`) into Table/Figure nodes.
    pub absorb_captions: bool,
    /// Strip `<think>...</think>` reasoning blocks (e.g., DeepSeek R1 / QwQ).
    pub strip_thinking_blocks: bool,
    /// Convert `mermaid` fenced code blocks into `Figure` nodes with editable Mermaid source.
    pub convert_mermaid_blocks: bool,
    /// Unwrap inverted `\`**bold**\`` inline code spans and strip backticks from non-code CJK prose terms.
    #[serde(default = "default_true")]
    pub clean_inline_code: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            strip_web_citations: true,
            strip_ai_pleasantries: true,
            normalize_emoji_bullets: true,
            strip_heading_numbers: true,
            absorb_captions: true,
            strip_thinking_blocks: true,
            convert_mermaid_blocks: true,
            clean_inline_code: true,
        }
    }
}

/// Dual-track clipboard input (mirrors browser/OS clipboard flavors).
#[derive(Debug, Clone, Default)]
pub struct ClipboardInput {
    pub plain: String,
    pub html: Option<String>,
}

impl ClipboardInput {
    pub fn from_markdown(md: impl Into<String>) -> Self {
        Self {
            plain: md.into(),
            html: None,
        }
    }

    pub fn from_clipboard(plain: impl Into<String>, html: Option<String>) -> Self {
        Self {
            plain: plain.into(),
            html,
        }
    }
}

/// Diagnostic metrics emitted by the cleaning pipeline.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanStats {
    pub used_html_track: bool,
    pub extracted_katex_nodes: usize,
    pub stripped_citations: usize,
    pub stripped_pleasantry_lines: usize,
    pub normalized_math_delimiters: usize,
    pub repaired_cjk_bolds: usize,
    pub stripped_heading_numbers: usize,
    pub absorbed_captions: usize,
    pub converted_mermaid_blocks: usize,
    #[serde(default)]
    pub cleaned_inline_codes: usize,
}

/// Full output of the 5-stage pipeline, keeping raw source for one-click fallback inspection.
#[derive(Debug, Clone)]
pub struct CleanResult {
    pub document: Document,
    pub normalized_markdown: String,
    pub stats: CleanStats,
}

/// Runs the complete 5-stage pipeline on raw Markdown text.
pub fn clean_markdown(input: &str, opts: &CleanOptions) -> CleanResult {
    clean_clipboard(&ClipboardInput::from_markdown(input), opts)
}

/// Runs the complete 5-stage pipeline on dual-track clipboard input.
pub fn clean_clipboard(input: &ClipboardInput, opts: &CleanOptions) -> CleanResult {
    let mut stats = CleanStats::default();

    // Stage 1: Clipboard dual-track extraction
    let s1 = stage1_clipboard::extract_clipboard(input, &mut stats);

    // Stage 2: Character & noise purification
    let s2 = stage2_noise::purify_noise(&s1, opts, &mut stats);

    // Stage 3: Syntax pre-repair (CJK bolds, 4-delimiter math, table tolerance)
    let s3 = stage3_syntax::repair_syntax(&s2, &mut stats);

    // Stage 4: Resilient Markdown + HTML table parsing into Semantic AST
    let raw_doc = stage4_parser::parse_to_ast(&s3);

    // Stage 5: Semantic purification (heading numbers, captions, Mermaid)
    let document = stage5_semantics::purify_semantics(raw_doc, opts, &mut stats);

    CleanResult {
        document,
        normalized_markdown: s3,
        stats,
    }
}

/// Pre-compiles hot `OnceLock<Regex>` DFAs across cleaning stages on a background thread
/// so the first `.md` import or clipboard paste has zero cold-start regex compilation latency.
pub fn warm_up() {
    let sample = "## 1.1 **“标题”**【1†source】\n\n公式 \\(E=mc^2\\) 与 ** 重点 **。\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
    let _ = clean_markdown(sample, &CleanOptions::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use lmdoc_ast::{BlockNode, DiagramKind, InlineNode, Mark};

    #[test]
    fn full_pipeline_cleans_dirty_llm_markdown() {
        let dirty = "\u{FEFF}好的，以下是为您整理的实验分析：\n\n\
## 1.1 **“核心结论”**与模型【1†source】\n\n\
能量满足 \\(E = mc^2\\) 且动量守恒。\n\n\
\\[\n\
F = \\frac{dp}{dt}\n\
\\]\n\n\
表 1：性能对比\n\
| 模型 | 延迟<br>(ms) | 备注 |\n\
| --- | --- | --- |\n\
| A | 12 |\n\n\
```mermaid\n\
graph TD\n\
  A --> B\n\
```\n\n\
希望这对您有帮助！";

        let res = clean_markdown(dirty, &CleanOptions::default());
        assert!(res.document.validate().is_ok());
        assert!(res.stats.stripped_citations >= 1);
        assert!(res.stats.stripped_pleasantry_lines >= 2);
        assert!(res.stats.normalized_math_delimiters >= 2);
        assert!(res.stats.stripped_heading_numbers >= 1);
        assert!(res.stats.absorbed_captions >= 1);
        assert!(res.stats.converted_mermaid_blocks == 1);

        // Heading number "1.1 " stripped and CJK bold preserved without bare asterisks
        match &res.document.content[0] {
            BlockNode::Heading { level, content, .. } => {
                assert_eq!(*level, 2);
                assert!(matches!(
                    &content[0],
                    InlineNode::Text { text, marks } if text == "“核心结论”" && marks.contains(&Mark::Bold)
                ));
            }
            other => panic!("expected Heading, got {other:?}"),
        }

        // Table has absorbed caption and padded missing column
        let table = res
            .document
            .content
            .iter()
            .find(|b| matches!(b, BlockNode::Table { .. }))
            .expect("table should exist");
        if let BlockNode::Table { caption, rows } = table {
            assert_eq!(caption.as_deref(), Some("表 1：性能对比"));
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[1].cells.len(), 3);
        }

        // Mermaid converted to Figure
        let fig = res
            .document
            .content
            .iter()
            .find(|b| matches!(b, BlockNode::Figure { .. }))
            .expect("figure should exist");
        if let BlockNode::Figure {
            diagram_kind,
            diagram_source,
            ..
        } = fig
        {
            assert_eq!(*diagram_kind, Some(DiagramKind::Mermaid));
            assert!(diagram_source.as_deref().unwrap().contains("graph TD"));
        }
    }

    #[test]
    fn llm_copy_button_inline_math_lists_and_blockquotes_stay_on_lossless_markdown_track() {
        let md = "- 第一项含公式 $x^2 + y^2 = r^2$\n- 第二项含行内代码 `vec![1, 2]`";
        let html = "<ul><li>第一项含公式 x2+y2=r2</li><li>第二项含行内代码 <code>vec![1, 2]</code></li></ul>";
        let res = clean_clipboard(
            &ClipboardInput::from_clipboard(md, Some(html.to_string())),
            &CleanOptions::default(),
        );
        assert!(!res.stats.used_html_track, "Copy-Button Markdown must stay lossless");
        assert!(res.normalized_markdown.contains("$x^2 + y^2 = r^2$"));
    }

    #[test]
    fn html_drag_select_preserves_nested_lists_strips_heading_permalinks_and_code_chrome() {
        let html = r##"
            <h2>实验方案<a href="#exp">#</a></h2>
            <ol>
                <li><p>外层步骤一</p>
                    <ul>
                        <li><p>子项 A</p></li>
                        <li><p>子项 B</p></li>
                    </ul>
                </li>
                <li><p>外层步骤二</p></li>
            </ol>
            <div class="code-header"><span>python</span><button>Copy code</button></div>
            <pre><code class="language-python">print(1)</code></pre>
        "##;
        let plain = "实验方案#\n外层步骤一\n子项 A\n子项 B\n外层步骤二\npython\nCopy code\nprint(1)";
        let res = clean_clipboard(
            &ClipboardInput::from_clipboard(plain, Some(html.to_string())),
            &CleanOptions::default(),
        );
        assert!(res.stats.used_html_track);
        // Heading permalink `#` stripped
        assert!(matches!(
            &res.document.content[0],
            BlockNode::Heading { content, .. } if lmdoc_ast::inlines_to_plain_text(content) == "实验方案"
        ));
        // Nested list preserved in AST
        let ol = res
            .document
            .content
            .iter()
            .find(|b| matches!(b, BlockNode::OrderedList { .. }))
            .expect("ordered list expected");
        if let BlockNode::OrderedList { items, .. } = ol {
            assert_eq!(items.len(), 2);
            assert!(items[0]
                .content
                .iter()
                .any(|b| matches!(b, BlockNode::BulletList { items: sub } if sub.len() == 2)));
        }
        // Leaked bare `python` label before code fence stripped
        assert!(!res
            .document
            .content
            .iter()
            .any(|b| matches!(b, BlockNode::Paragraph { content, .. } if lmdoc_ast::inlines_to_plain_text(content).trim() == "python")));
    }

    #[test]
    fn purifies_search_banners_details_thinking_bare_chatgpt_pills_multiline_math_and_space_padded_math() {
        let bare_pill = concat!("[docs.local](", "https", "://docs.local/a?utm_source=chatgpt.com)");
        let paper_link = concat!("[[1] 原始论文](", "https", "://docs.local/paper/1234)");
        let raw = format!(
            "已搜索 8 个网页\n\
已深度思考（用时 12.5 秒）\n\
<details><summary>Thinking Process</summary>internal reasoning</details>\n\
好的，我来为您整理结论：\n\n\
## Chapter 1: 理论推导\n\n\
结论参考 {bare_pill} 与 {paper_link}。\n\n\
行内空格公式 $ \\alpha + \\beta = 1 $ 与价格 $ 100 到 $ 200 互不干扰。\n\n\
$$ \\begin{{aligned}}\n\
a &= b + c \\\\\n\
d &= e\n\
\\end{{aligned}} $$\n\n\
附表 S1：性能数据\n\
| 指标 | 数值 |\n\
| — | — |\n\
| 速度 | 10x |\n\n\
pythonCopy code\n\
```python\n\
x = 1\n\
```\n\n\
如有需要，我可以继续为您补充细节。"
        );
        let res = clean_markdown(&raw, &CleanOptions::default());
        assert!(res.document.validate().is_ok());
        assert!(!res.normalized_markdown.contains("已搜索 8 个网页"));
        assert!(!res.normalized_markdown.contains("internal reasoning"));
        assert!(!res.normalized_markdown.contains("utm_source=chatgpt.com"));
        assert!(!res.normalized_markdown.contains("pythonCopy code"));
        assert!(!res.normalized_markdown.contains("如有需要"));

        // Chapter 1: stripped from heading
        assert!(matches!(
            &res.document.content[0],
            BlockNode::Heading { content, .. } if lmdoc_ast::inlines_to_plain_text(content) == "理论推导"
        ));
        // Nested bracket link `[[1] 原始论文](...)` parsed cleanly as a Link
        assert!(res.document.content.iter().any(|b| match b {
            BlockNode::Paragraph { content, .. } => content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks }
                    if text == "[1] 原始论文" && marks.iter().any(|m| matches!(m, Mark::Link { .. }))
            )),
            _ => false,
        }));
        // Space-padded LaTeX parsed as MathInline, while `$ 100 到 $ 200` stays plain text
        let all_math_inline: Vec<&str> = res
            .document
            .content
            .iter()
            .filter_map(|b| match b {
                BlockNode::Paragraph { content, .. } => Some(content),
                _ => None,
            })
            .flatten()
            .filter_map(|n| match n {
                InlineNode::MathInline { latex } => Some(latex.as_str()),
                _ => None,
            })
            .collect();
        assert!(all_math_inline.contains(&r"\alpha + \beta = 1"));
        assert!(res.document.content.iter().any(|b| match b {
            BlockNode::Paragraph { content, .. } => lmdoc_ast::inlines_to_plain_text(content).contains("$ 100 到 $ 200"),
            _ => false,
        }));
        // Multi-line `$$ \begin{aligned} ... \end{aligned} $$` parsed as MathBlock
        assert!(res.document.content.iter().any(|b| match b {
            BlockNode::MathBlock { latex } => latex.contains(r"\begin{aligned}") && latex.contains("d &= e"),
            _ => false,
        }));
        // Unicode em-dash table separator parsed & `附表 S1：` absorbed
        assert!(res.document.content.iter().any(|b| match b {
            BlockNode::Table { caption, rows } => {
                caption.as_deref() == Some("附表 S1：性能数据") && rows.len() == 2
            }
            _ => false,
        }));
    }

    #[test]
    fn adversarial_first_principles_audit_covers_all_five_stages() {
        // 1. Stage 1 HTML track: whitespace-padded tags, inline underline/strike, ztext-math img
        let html = r#"<p>这是<strong> 重要 </strong>结论与<strong> </strong>空标签，<span style="text-decoration: underline;">下划线</span>和<span style="text-decoration: line-through;">删除</span>，以及<img class="ztext-math" data-eeimg="1" alt="a + b = c" src="/equation?tex=a%2Bb%3Dc"/>。</p>"#;
        let html_res = clean_clipboard(
            &ClipboardInput::from_clipboard("这是重要结论", Some(html.to_string())),
            &CleanOptions::default(),
        );
        assert!(html_res.stats.used_html_track);
        assert!(!html_res.normalized_markdown.contains("****"));
        assert!(html_res.normalized_markdown.contains("**重要**"));
        assert!(html_res.normalized_markdown.contains("<u>下划线</u>"));
        assert!(html_res.normalized_markdown.contains("~~删除~~"));
        assert!(html_res.normalized_markdown.contains("$a + b = c$"));

        // 2. Stages 2–5: paired bold integrity, nested-paren bare LaTeX, \text{中文} in bare LaTeX,
        //    missing heading space before numbered title, split bold heading number, Pandoc ~sub~/^sup^,
        //    HTML entities, space-padded short math vs English prose, Obsidian callout, AI disclaimer footer
        let md = "\
##1.1 核心发现\n\n\
### **第一章：** 研究背景\n\n\
对比 **A** and **B** 的反应式 H~2~O 与 10^-6^，且满足 $ x > 0 $ 以及 3 &times; 10&deg;C，但 $ price + tax $ 不是公式。\n\n\
嵌套括号公式 ( f(x) = \\frac{\\sin(x)}{x} ) 与带中文下标：\n\n\
E_{\\text{总}} = \\frac{1}{2} m v^2\n\n\
> [!ABSTRACT] 摘要\n\
> 核心结论。\n\n\
内容由 AI 生成，请仔细甄别。\n";

        let res = clean_markdown(md, &CleanOptions::default());
        assert!(res.document.validate().is_ok());

        // `**A** and **B**` must NOT eat spaces or cross-match
        assert!(
            res.normalized_markdown.contains("**A** and **B**"),
            "paired bold corrupted: {}",
            res.normalized_markdown
        );
        // Nested-paren bare LaTeX recovered
        assert!(
            res.normalized_markdown.contains(r"$f(x) = \frac{\sin(x)}{x}$"),
            "nested paren latex not recovered: {}",
            res.normalized_markdown
        );
        // Bare LaTeX with \text{总} recovered as MathBlock
        assert!(res.document.content.iter().any(|b| matches!(
            b,
            BlockNode::MathBlock { latex } if latex.contains(r"E_{\text{总}}")
        )));
        // `##1.1 核心发现` -> Heading(2, "核心发现") and `### **第一章：** 研究背景` -> Heading(3, "研究背景")
        let headings: Vec<(u8, String)> = res
            .document
            .content
            .iter()
            .filter_map(|b| match b {
                BlockNode::Heading { level, content, .. } => {
                    Some((*level, lmdoc_ast::inlines_to_plain_text(content)))
                }
                _ => None,
            })
            .collect();
        assert!(headings.contains(&(2, "核心发现".to_string())), "headings: {headings:?}");
        assert!(headings.contains(&(3, "研究背景".to_string())), "headings: {headings:?}");

        // Pandoc ~2~ / ^-6^, HTML entities ×/°, space-padded `$ x > 0 $`, and rejected `$ price + tax $`
        let all_inlines: Vec<&InlineNode> = res
            .document
            .content
            .iter()
            .filter_map(|b| match b {
                BlockNode::Paragraph { content, .. } => Some(content),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(all_inlines.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "2" && marks.contains(&Mark::Subscript)
        )));
        assert!(all_inlines.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "-6" && marks.contains(&Mark::Superscript)
        )));
        assert!(all_inlines
            .iter()
            .any(|n| matches!(n, InlineNode::MathInline { latex } if latex == "x > 0")));
        assert!(!all_inlines
            .iter()
            .any(|n| matches!(n, InlineNode::MathInline { latex } if latex.contains("price"))));
        let plain_joined: String = res
            .document
            .content
            .iter()
            .filter_map(|b| match b {
                BlockNode::Paragraph { content, .. } => Some(lmdoc_ast::inlines_to_plain_text(content)),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(plain_joined.contains("3 × 10°C"), "entities not decoded: {plain_joined}");
        assert!(!plain_joined.contains("内容由 AI 生成"), "disclaimer not stripped: {plain_joined}");

        // Obsidian [!ABSTRACT] callout parsed as Callout
        assert!(res
            .document
            .content
            .iter()
            .any(|b| matches!(b, BlockNode::Callout { .. })));
    }

    #[test]
    fn adversarial_pass2_guards_ranges_currency_bold_fullwidth_tables_and_multistyle_html() {
        // 1. Stage 1: multi-property inline style span (bold + italic + underline) & <dl>/<dt>/<dd>
        let html = r#"<p>测试<span style="font-weight: 700; font-style: italic; text-decoration: underline;">复合样式</span></p><dl><dt>LMDoc</dt><dd>本地文档编译器</dd></dl>"#;
        let html_res = clean_clipboard(
            &ClipboardInput::from_clipboard("测试复合样式", Some(html.to_string())),
            &CleanOptions::default(),
        );
        assert!(html_res.stats.used_html_track);
        let has_all_three_marks = html_res.document.content.iter().any(|b| match b {
            BlockNode::Paragraph { content, .. } => content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks }
                    if text == "复合样式"
                        && marks.contains(&Mark::Bold)
                        && marks.contains(&Mark::Italic)
                        && marks.contains(&Mark::Underline)
            )),
            _ => false,
        });
        assert!(has_all_three_marks, "multi-property span lost marks: {:?}", html_res.document.content);
        let has_def_list = html_res.document.content.iter().any(|b| match b {
            BlockNode::Paragraph { content, .. } => {
                let txt = lmdoc_ast::inlines_to_plain_text(content);
                txt.contains("LMDoc") && txt.contains("本地文档编译器")
            }
            _ => false,
        });
        assert!(has_def_list, "dl/dt/dd not preserved: {:?}", html_res.document.content);

        // 2. Stages 2–4: bidi isolates, leading ideographic space before heading vs prose indent,
        //    <reasoning>, bare citeturn0search0, currency-straddling bold, fullwidth pipe table,
        //    and Chinese tilde numeric ranges vs genuine Pandoc H~2~O / (CH~3~)~2~ / 10^-6^
        let md = "\
<reasoning>hidden chain of thought</reasoning>\n\
\u{3000}## 1.2 实验结果\n\n\
\u{3000}\u{3000}温度范围 20~30℃、40~60%，预算10~20万元（含3~5%税费），约~100~元。\n\n\
花费 $100 购买 ** 重点商品 ** 共计 $200，参考结论\u{2066}citeturn0search0turn0search1\u{2069}与【turn0news2】。\n\n\
分子式 (CH~3~)~2~ 与 10^-6^ 正常解析。\n\n\
｜ 指标 ｜ 数值 ｜\n\
｜ --- ｜ --- ｜\n\
｜ 延迟 ｜ 12ms ｜\n";

        let res = clean_markdown(md, &CleanOptions::default());
        assert!(res.document.validate().is_ok());
        assert!(!res.normalized_markdown.contains("hidden chain"));
        assert!(!res.normalized_markdown.contains("citeturn0search0"));
        assert!(!res.normalized_markdown.contains("turn0news2"));
        assert!(!res.normalized_markdown.contains('\u{2066}'));

        // Leading `\u{3000}` stripped before `## 1.2 实验结果` -> Heading(2, "实验结果")
        assert!(matches!(
            &res.document.content[0],
            BlockNode::Heading { level: 2, content, .. }
                if lmdoc_ast::inlines_to_plain_text(content) == "实验结果"
        ));

        // Prose `\u{3000}\u{3000}` preserved AND zero false subscripts on Chinese numeric ranges
        let BlockNode::Paragraph { content: range_inlines, .. } = &res.document.content[1] else {
            panic!("expected paragraph at index 1, got {:?}", res.document.content[1]);
        };
        assert!(
            !range_inlines
                .iter()
                .any(|n| matches!(n, InlineNode::Text { marks, .. } if marks.contains(&Mark::Subscript))),
            "Chinese numeric range falsely parsed as Subscript: {range_inlines:?}"
        );
        let range_plain = lmdoc_ast::inlines_to_plain_text(range_inlines);
        assert!(
            res.normalized_markdown.contains("\u{3000}\u{3000}温度范围"),
            "prose indent lost in normalized_markdown: {}",
            res.normalized_markdown
        );
        assert!(range_plain.contains("20~30℃、40~60%"));
        assert!(range_plain.contains("约~100~元"));

        // Currency-straddling `** 重点商品 **` repaired into Bold
        assert!(
            res.normalized_markdown.contains("**重点商品**"),
            "currency straddling broke bold repair: {}",
            res.normalized_markdown
        );

        // Genuine Pandoc `(CH~3~)~2~` and `10^-6^` still parsed cleanly
        let all_inlines: Vec<&InlineNode> = res
            .document
            .content
            .iter()
            .filter_map(|b| match b {
                BlockNode::Paragraph { content, .. } => Some(content),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(all_inlines.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "3" && marks.contains(&Mark::Subscript)
        )));
        assert!(all_inlines.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "2" && marks.contains(&Mark::Subscript)
        )));
        assert!(all_inlines.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "-6" && marks.contains(&Mark::Superscript)
        )));

        // Fullwidth pipe table parsed as BlockNode::Table
        assert!(res.document.content.iter().any(|b| matches!(
            b,
            BlockNode::Table { rows, .. } if rows.len() == 2 && rows[0].cells.len() == 2
        )));
    }

    #[test]
    fn adversarial_pass3_pre_lines_nested_fence_triple_star_brackets_and_unicode_math() {
        // 1. Stage 1: <pre> with <div class="line"> + <br> AND nested ``` inside code must preserve
        //    newlines and dynamically use a 4-backtick fence!
        let html = r#"<pre><code class="language-markdown"><div class="line">```python</div><div class="line">print(1)<br/>print(2)</div><div class="line">```</div></code></pre>"#;
        let html_res = clean_clipboard(
            &ClipboardInput::from_clipboard("print(1)", Some(html.to_string())),
            &CleanOptions::default(),
        );
        assert!(html_res.stats.used_html_track);
        let code_block = html_res
            .document
            .content
            .iter()
            .find_map(|b| match b {
                BlockNode::CodeBlock { language, code } => Some((language.as_deref(), code.as_str())),
                _ => None,
            })
            .expect("code block must survive nested backticks");
        assert_eq!(code_block.0, Some("markdown"));
        assert!(code_block.1.contains("```python\nprint(1)\nprint(2)\n```"), "got: {:?}", code_block.1);

        // 2. Stages 3 & 5 + OMML: triple-star space-padded bold-italic, 【一】 heading number,
        //    sub-table caption `表 1a：`, and Unicode blackboard-bold/set/logic symbols in math
        let md = "\
## 【一】 核心方法\n\n\
包含 *** 关键结论 *** 以及公式 $∀x∈ℝⁿ, x² ≥ 0 ⇒ x ∉ ∅$。\n\n\
表 1a：子实验对比\n\
| 组别 | 数值 |\n\
| --- | --- |\n\
| A | 1 |\n";

        let res = clean_markdown(md, &CleanOptions::default());
        assert!(res.document.validate().is_ok());
        assert!(matches!(
            &res.document.content[0],
            BlockNode::Heading { level: 2, content, .. }
                if lmdoc_ast::inlines_to_plain_text(content) == "核心方法"
        ));
        assert!(
            res.normalized_markdown.contains("***关键结论***"),
            "triple star bold-italic not repaired: {}",
            res.normalized_markdown
        );
        assert!(res.document.content.iter().any(|b| matches!(
            b,
            BlockNode::Table { caption, .. } if caption.as_deref() == Some("表 1a：子实验对比")
        )));
        let math_latex = res
            .document
            .content
            .iter()
            .filter_map(|b| match b {
                BlockNode::Paragraph { content, .. } => Some(content),
                _ => None,
            })
            .flatten()
            .find_map(|n| match n {
                InlineNode::MathInline { latex } => Some(latex.as_str()),
                _ => None,
            })
            .expect("inline math expected");
        assert!(math_latex.contains(r"\forall x\in\mathbb{R}^{n}"), "got: {math_latex}");
        assert!(math_latex.contains(r"\Rightarrow x \notin \emptyset"), "got: {math_latex}");
    }

    #[test]
    fn adversarial_pass4_currency_before_bare_paren_orphan_hr_html_table_sup_and_escapes() {
        // 1. Bare `$100` before Gemini bare-paren formula must NOT block `( f(x) = \frac{1}{x} )` recovery;
        //    trailing orphan `---` before a stripped AI pleasantry must be removed;
        //    `\^` and `\=` escapes must render literally without triggering superscript/highlight;
        //    HTML table `<sup class="ref">` / `<SUB>` must preserve Superscript/Subscript marks.
        let md = "\
预算 $100 时满足 ( f(x) = \\frac{1}{x} )，且 2\\^3 与 \\==原文\\== 保持字面值。\n\n\
<table><tr><th>指标</th><th>化学式</th></tr><tr><td>注<sup class=\"ref\">1</sup></td><td>H<SUB class=\"c\">2</SUB>O</td></tr></table>\n\n\
---\n\n\
希望这对您有帮助！";

        let res = clean_markdown(md, &CleanOptions::default());
        assert!(res.document.validate().is_ok());

        // Bare-paren formula recovered despite preceding bare `$100`
        assert!(
            res.normalized_markdown.contains(r"$f(x) = \frac{1}{x}$"),
            "currency blocked bare-paren latex: {}",
            res.normalized_markdown
        );
        // Orphan trailing `---` stripped along with AI pleasantry
        assert!(
            !res.normalized_markdown.trim_end().ends_with("---"),
            "orphan trailing HR leaked: {}",
            res.normalized_markdown
        );
        // Escaped `\^` and `\=` stayed literal (no Superscript or Highlight on `3` / `原文`)
        let BlockNode::Paragraph { content: p_inlines, .. } = &res.document.content[0] else {
            panic!("expected paragraph");
        };
        let p_plain = lmdoc_ast::inlines_to_plain_text(p_inlines);
        assert!(p_plain.contains("2^3"), "escaped caret broken: {p_plain}");
        assert!(p_plain.contains("==原文=="), "escaped highlight broken: {p_plain}");
        assert!(!p_inlines.iter().any(|n| matches!(
            n,
            InlineNode::Text { marks, .. } if marks.iter().any(|m| matches!(m, Mark::Highlight { .. } | Mark::Superscript))
        )));

        // HTML table `<sup class="ref">1</sup>` and `<SUB class="c">2</SUB>` preserved as native marks
        let table = res
            .document
            .content
            .iter()
            .find(|b| matches!(b, BlockNode::Table { .. }))
            .expect("html table expected");
        if let BlockNode::Table { rows, .. } = table {
            assert!(rows[1].cells[0].content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks } if text == "1" && marks.contains(&Mark::Superscript)
            )));
            assert!(rows[1].cells[1].content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks } if text == "2" && marks.contains(&Mark::Subscript)
            )));
        }
    }
}
