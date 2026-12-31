use crate::{CleanOptions, CleanStats};
use lmdoc_ast::{BlockNode, DiagramKind, Document, InlineNode, Mark, inlines_to_plain_text};
use regex::Regex;
use std::sync::OnceLock;

/// Stage 5: Chinese document semantic purification & non-standard graphic conversion.
///
/// Key first-principles anti-false-deletion invariants:
/// 1. **Heading number stripping** requires an explicit section delimiter (`1. `, `1.1 `, `1、`,
///    `一、`, `（一）`, `(1) `, `第一章 `) and NEVER strips bare integers/years like `2026 年度总结`
///    or `3 个核心问题`, nor empties a heading.
/// 2. **Caption absorption** rejects full body-prose sentences (ending in `。`/`！`/`？` or
///    starting with prose verbs like `展示了`/`给出了`/`shows `/`lists `).
/// 3. **Mermaid conversion** preserves editable Mermaid source inside a semantic `Figure` node.
/// 4. **Inline code purification** repairs inverted `` `**bold**` `` wrappers and strips backticks
///    from LLM-abused CJK prose terms without ever touching ASCII identifiers, file paths, globs,
///    CLI flags, function calls, or fenced `CodeBlock`s.
pub fn purify_semantics(mut doc: Document, opts: &CleanOptions, stats: &mut CleanStats) -> Document {
    // Pass 1: Heading number stripping & Mermaid conversion
    for block in &mut doc.content {
        match block {
            BlockNode::Heading { content, .. } if opts.strip_heading_numbers => {
                if strip_heading_prefix_inlines(content) {
                    stats.stripped_heading_numbers += 1;
                }
            }
            BlockNode::CodeBlock { language, code }
                if opts.convert_mermaid_blocks
                    && language
                        .as_deref()
                        .map(|l| l.eq_ignore_ascii_case("mermaid") || l.eq_ignore_ascii_case("mmd"))
                        .unwrap_or(false) =>
            {
                let src_code = code.clone();
                *block = BlockNode::Figure {
                    src: None,
                    alt: Some("Mermaid Diagram".to_string()),
                    caption: None,
                    diagram_kind: Some(DiagramKind::Mermaid),
                    diagram_source: Some(src_code),
                    width_pct: None,
                    align: None,
                };
                stats.converted_mermaid_blocks += 1;
            }
            BlockNode::CodeBlock { language, code }
                if opts.convert_mermaid_blocks
                    && language
                        .as_deref()
                        .map(|l| l.eq_ignore_ascii_case("svg"))
                        .unwrap_or(false)
                    && code.to_ascii_lowercase().contains("<svg") =>
            {
                let src_code = code.clone();
                *block = BlockNode::Figure {
                    src: None,
                    alt: Some("SVG Diagram".to_string()),
                    caption: None,
                    diagram_kind: Some(DiagramKind::Svg),
                    diagram_source: Some(src_code),
                    width_pct: None,
                    align: None,
                };
                stats.converted_mermaid_blocks += 1;
            }
            _ => {}
        }
    }

    // Pass 2: Caption absorption
    if opts.absorb_captions {
        doc.content = absorb_adjacent_captions(doc.content, stats);
    }

    // Pass 3: Inline code purification (repair inverted `**bold**` & strip CJK pseudo-code backticks)
    if opts.clean_inline_code {
        purify_inline_codes_in_blocks(&mut doc.content, stats);
    }

    doc
}

/// Public entry point for purifying legacy inline-code bold wrappers & CJK pseudo-code backticks
/// on an already-parsed `Document` (e.g. when reopening `.lmdoc.json` projects or autosaved drafts).
pub fn purify_inline_codes(doc: &mut Document, stats: &mut CleanStats) {
    purify_inline_codes_in_blocks(&mut doc.content, stats);
}

fn purify_inline_codes_in_blocks(blocks: &mut [BlockNode], stats: &mut CleanStats) {
    for block in blocks {
        match block {
            BlockNode::Heading { content, .. } | BlockNode::Paragraph { content, .. } => {
                purify_inline_codes_in_inlines(content, stats);
            }
            BlockNode::BulletList { items } | BlockNode::OrderedList { items, .. } => {
                for item in items {
                    purify_inline_codes_in_blocks(&mut item.content, stats);
                }
            }
            BlockNode::Blockquote { content } | BlockNode::Callout { content, .. } => {
                purify_inline_codes_in_blocks(content, stats);
            }
            BlockNode::Table { rows, .. } => {
                for row in rows {
                    for cell in &mut row.cells {
                        purify_inline_codes_in_inlines(&mut cell.content, stats);
                    }
                }
            }
            // Never touch fenced CodeBlock, MathBlock, Figure, or PageBreak
            BlockNode::CodeBlock { .. }
            | BlockNode::MathBlock { .. }
            | BlockNode::Figure { .. }
            | BlockNode::PageBreak => {}
        }
    }
}

fn purify_inline_codes_in_inlines(inlines: &mut Vec<InlineNode>, stats: &mut CleanStats) {
    let old = std::mem::take(inlines);
    let mut out = Vec::with_capacity(old.len());

    for node in old {
        let InlineNode::Text { text, marks } = node else {
            out.push(node);
            continue;
        };
        if !marks.contains(&Mark::Code) {
            out.push(InlineNode::Text { text, marks });
            continue;
        }

        // 1. Repair inverted/embedded `**bold**` or `***bold+italic***` inside backticks
        //    (handles whole-span, prefix/suffix, and multiple bold spans while strictly guarding real code)
        if let Some(segments) = split_embedded_bold_in_code(&text) {
            let combined_plain: String = segments.iter().map(|(s, _, _)| s.as_str()).collect();
            let whole_is_cjk_prose = is_cjk_pseudo_code_prose(&combined_plain);
            for (seg_text, add_bold, add_italic) in segments {
                if seg_text.is_empty() {
                    continue;
                }
                let mut seg_marks = marks.clone();
                if add_bold && !seg_marks.contains(&Mark::Bold) {
                    seg_marks.push(Mark::Bold);
                }
                if add_italic && !seg_marks.contains(&Mark::Italic) {
                    seg_marks.push(Mark::Italic);
                }
                if whole_is_cjk_prose || is_cjk_pseudo_code_prose(&seg_text) {
                    seg_marks.retain(|m| *m != Mark::Code);
                }
                out.push(InlineNode::Text {
                    text: seg_text,
                    marks: seg_marks,
                });
            }
            stats.cleaned_inline_codes += 1;
            continue;
        }

        // 2. Strip Mark::Code from obvious LLM-abused CJK prose terms (never touching real code)
        let mut next_marks = marks;
        if is_cjk_pseudo_code_prose(&text) {
            next_marks.retain(|m| *m != Mark::Code);
            stats.cleaned_inline_codes += 1;
        }
        out.push(InlineNode::Text {
            text,
            marks: next_marks,
        });
    }

    *inlines = out;
}

/// Scans an inline code span for embedded `***...***` or `**...**` bold markers mistakenly placed
/// inside backticks by an LLM (e.g. `` `**核心结论**` ``, `` `**核心结论**：详见表1` ``,
/// `` `**A** 与 **B**` ``, `` `***重点***` ``), while strictly refusing real code constructs such as
/// `**kwargs`, `foo(**a, **b)`, `x**2 + y**3`, `2 ** 3 + 4 ** 5`, `a ** b + c ** d`, `**/*`, `**/foo/**`, or `/** doc */`.
fn split_embedded_bold_in_code(raw: &str) -> Option<Vec<(String, bool, bool)>> {
    if !raw.contains("**") {
        return None;
    }

    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut plain_buf = String::new();
    let mut segments: Vec<(String, bool, bool)> = Vec::new();
    let mut found_any = false;

    while i < bytes.len() {
        let rest = &raw[i..];
        let prev_char = if i > 0 {
            raw[..i].chars().next_back()
        } else {
            None
        };
        let prev_is_code_edge = prev_char
            .map(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '*' | '/'))
            .unwrap_or(false);

        if !prev_is_code_edge {
            let candidate = if let Some(after_tri) = rest.strip_prefix("***") {
                Some((3usize, "***", after_tri, true, true))
            } else {
                rest.strip_prefix("**")
                    .map(|after_dbl| (2usize, "**", after_dbl, true, false))
            };

            if let Some((dlen, delim, after_open, add_bold, add_italic)) = candidate {
                if let Some(close_rel) = after_open.find(delim) {
                    let inner = &after_open[..close_rel];
                    let after_close = &after_open[close_rel + dlen..];
                    let next_char = after_close.chars().next();
                    let next_is_code_edge = next_char
                        .map(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '*' | '/'))
                        .unwrap_or(false);

                    if !next_is_code_edge && is_valid_inverted_bold_inner(inner) {
                        if !plain_buf.is_empty() {
                            segments.push((std::mem::take(&mut plain_buf), false, false));
                        }
                        segments.push((inner.trim().to_string(), add_bold, add_italic));
                        found_any = true;
                        i += dlen + close_rel + dlen;
                        continue;
                    }
                }
            }
        }

        let ch = rest.chars().next()?;
        plain_buf.push(ch);
        i += ch.len_utf8();
    }

    if !found_any {
        return None;
    }
    if !plain_buf.is_empty() {
        segments.push((plain_buf, false, false));
    }
    Some(segments)
}

fn is_valid_inverted_bold_inner(inner: &str) -> bool {
    let trimmed = inner.trim();
    if trimmed.is_empty() || inner.contains('\n') {
        return false;
    }
    // Reject glob/comment/operator edges (`**/*`, `**/foo/**`, `/** doc */`, `****`)
    if inner.starts_with(['*', '/']) || inner.ends_with(['*', '/']) {
        return false;
    }
    if trimmed.starts_with(['*', '/']) || trimmed.ends_with(['*', '/']) {
        return false;
    }
    // Must contain at least one letter, digit, or CJK character (repairs `**38.8%**`, `**2026**`,
    // `**14.68 GB**`, while rejecting pure operator spans like `** == **` or `** + **`).
    let has_cjk = trimmed.chars().any(is_cjk_han);
    if !has_cjk && !trimmed.chars().any(|c| c.is_alphanumeric()) {
        return false;
    }
    // Reject spaced ASCII arithmetic expressions like `2 ** 3 + 4 ** 5` or `a ** b + c ** d`
    if !has_cjk
        && inner.starts_with(' ')
        && inner.ends_with(' ')
        && trimmed
            .chars()
            .any(|c| matches!(c, '+' | '-' | '/' | '=' | '%' | '<' | '>' | '&' | '|' | ',' | ';'))
    {
        return false;
    }
    true
}

fn is_cjk_han(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c)
}

/// Strictly detects LLM-abused CJK prose wrapped in inline backticks (e.g. `` `能量守恒` ``,
/// `` `核心架构` ``, `` `零泄漏（Zero-Leakage）` ``), with zero false positives on ASCII code,
/// file paths, CLI flags, snake_case/camelCase identifiers, function calls, or expressions.
fn is_cjk_pseudo_code_prose(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    // Must contain at least one CJK Han character (never strips pure ASCII/Latin code tokens)
    if !s.chars().any(is_cjk_han) {
        return false;
    }
    // Reject any code/shell/path/operator syntax characters
    if s.chars().any(|c| {
        matches!(
            c,
            '_' | '/' | '\\' | '`' | '=' | '+' | '*' | '<' | '>' | '{' | '}' | '[' | ']' | '|'
                | '~' | '^' | '@' | '#' | '$' | '%' | '&' | ';' | '"' | '\''
        )
    }) {
        return false;
    }
    // Reject CLI double-dash flags or arrow operators
    if s.contains("--") || s.contains("::") || s.contains("->") || s.contains("=>") {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    for i in 0..chars.len() {
        // Reject dotted identifiers / file extensions (`foo.rs`, `a.b`, `配置.json`)
        if chars[i] == '.' {
            let prev_alnum =
                i > 0 && (chars[i - 1].is_ascii_alphanumeric() || is_cjk_han(chars[i - 1]));
            let next_ascii_alpha = i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic();
            if prev_alnum && next_ascii_alpha {
                return false;
            }
        }
        // Reject function calls like `calc(参数)` or `打印(x)`
        if chars[i] == '('
            && i > 0
            && (chars[i - 1].is_ascii_alphanumeric() || is_cjk_han(chars[i - 1]))
        {
            return false;
        }
        // Reject camelCase ASCII identifiers (lowercase followed by uppercase, e.g. `myVar`)
        if i > 0 && chars[i - 1].is_ascii_lowercase() && chars[i].is_ascii_uppercase() {
            return false;
        }
    }
    true
}

fn strip_heading_prefix_inlines(content: &mut Vec<InlineNode>) -> bool {
    static HEADING_NUM_RE: OnceLock<Regex> = OnceLock::new();
    static BARE_NUM_NODE_RE: OnceLock<Regex> = OnceLock::new();
    // Explicit section numbering patterns ONLY (never bare `\d+ ` like `2026 年度总结` or `3 个方法`):
    // - Multi-level decimal: `1.1 `, `2.3.4 `, `1.1. `
    // - Single-level decimal with explicit dot or Chinese enum comma: `1. `, `12. `, `1、` (1-3 digits, never 4-digit year `2026.`)
    // - Chinese numerals: `一、`, `十二、`
    // - Parenthesized numerals: `（一）`, `(1) `, `（12）`
    // - Chapter/Section labels: `第1章 `, `第一章：`, `第 1 章 `
    let re = HEADING_NUM_RE.get_or_init(|| {
        Regex::new(
            r"^(?:\d+\.\d+(?:\.\d+)*\.?\s+|\d{1,3}[.）)]\s+|\d{1,3}、\s*|[一二三四五六七八九十]+(?:、\s*|\.\s+)|[（(【][一二三四五六七八九十\d]+[）)】]\s*|第\s*[一二三四五六七八九十\d]+\s*[章节部分篇]\s*(?:[:：.\-]\s*|\s+)|(?i)(?:Chapter|Section|Part)\s+\d+(?:\.\d+)*\s*[:：.\-]?\s+)",
        )
        .unwrap()
    });

    let only_node = content.len() == 1;
    if let Some(InlineNode::Text { text, .. }) = content.first_mut() {
        if let Some(m) = re.find(text) {
            let stripped = text[m.end()..].to_string();
            // Never empty the entire heading (e.g., if the heading only contained a number)
            if stripped.trim().is_empty() && only_node {
                return false;
            }
            *text = stripped;
            if text.is_empty() {
                content.remove(0);
                if let Some(InlineNode::Text { text: next_text, .. }) = content.first_mut() {
                    let trimmed = next_text.trim_start_matches([' ', '\t']).to_string();
                    *next_text = trimmed;
                    if next_text.is_empty() && content.len() > 1 {
                        content.remove(0);
                    }
                }
            }
            return true;
        }
    }

    // Handle split bold-number prefix like `## **1.1** 核心结论` or `## **第一章** 背景`
    if content.len() >= 2 {
        let bare_re = BARE_NUM_NODE_RE.get_or_init(|| {
            Regex::new(
                r"^(?:\d+\.\d+(?:\.\d+)*\.?|\d{1,3}[.、）)]|[一二三四五六七八九十]+[、.]|[（(【][一二三四五六七八九十\d]+[）)】]|第\s*[一二三四五六七八九十\d]+\s*[章节部分篇][:：.\-]?)$",
            )
            .unwrap()
        });
        let first_matches = matches!(
            content.first(),
            Some(InlineNode::Text { text, .. }) if bare_re.is_match(text.trim())
        );
        if first_matches {
            content.remove(0);
            if let Some(InlineNode::Text { text, .. }) = content.first_mut() {
                let trimmed = text.trim_start_matches([' ', '\t', '：', ':', '、']).to_string();
                *text = trimmed;
                if text.is_empty() && content.len() > 1 {
                    content.remove(0);
                }
            }
            return true;
        }
    }
    false
}

fn absorb_adjacent_captions(blocks: Vec<BlockNode>, stats: &mut CleanStats) -> Vec<BlockNode> {
    let mut out: Vec<BlockNode> = Vec::with_capacity(blocks.len());
    let mut i = 0;

    while i < blocks.len() {
        // Case A: Paragraph matching table caption immediately BEFORE a Table
        if let BlockNode::Paragraph { content, .. } = &blocks[i] {
            let text = inlines_to_plain_text(content).trim().to_string();
            if is_table_caption(&text) {
                if let Some(BlockNode::Table { caption, rows }) = blocks.get(i + 1) {
                    if caption.is_none() {
                        out.push(BlockNode::Table {
                            caption: Some(text),
                            rows: rows.clone(),
                        });
                        stats.absorbed_captions += 1;
                        i += 2;
                        continue;
                    }
                }
            }
        }

        // Case B: Figure immediately followed by a Paragraph matching figure caption
        if let BlockNode::Figure {
            src,
            alt,
            caption,
            diagram_kind,
            diagram_source,
            width_pct,
            align,
        } = &blocks[i]
        {
            if caption.is_none() {
                if let Some(BlockNode::Paragraph { content, .. }) = blocks.get(i + 1) {
                    let text = inlines_to_plain_text(content).trim().to_string();
                    if is_figure_caption(&text) {
                        out.push(BlockNode::Figure {
                            src: src.clone(),
                            alt: alt.clone(),
                            caption: Some(text),
                            diagram_kind: *diagram_kind,
                            diagram_source: diagram_source.clone(),
                            width_pct: *width_pct,
                            align: *align,
                        });
                        stats.absorbed_captions += 1;
                        i += 2;
                        continue;
                    }
                }
            }
        }

        out.push(blocks[i].clone());
        i += 1;
    }

    out
}

fn looks_like_prose_reference(full: &str, remainder: &str) -> bool {
    // Full-sentence punctuation at end strongly indicates body prose, not a caption
    if full.ends_with(['。', '！', '？', '!', '?']) {
        return true;
    }
    let rem = remainder.trim_start();
    const CN_PROSE_VERBS: &[&str] = &[
        "展示", "显示", "给出", "列出", "表明", "可见", "如下", "总结", "对比了", "说明", "描述了",
        "汇总", "统计了", "反映了", "描绘了", "中", "的",
    ];
    if CN_PROSE_VERBS.iter().any(|v| rem.starts_with(v)) {
        return true;
    }
    let lower = rem.to_ascii_lowercase();
    const EN_PROSE_VERBS: &[&str] = &[
        "shows ",
        "lists ",
        "presents ",
        "summarizes ",
        "illustrates ",
        "demonstrates ",
        "compares ",
        "depicts ",
        "reports ",
        "provides ",
        "contains ",
        "highlights ",
        "is ",
        "are ",
    ];
    EN_PROSE_VERBS.iter().any(|v| lower.starts_with(v))
}

fn is_table_caption(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"^(?:(?:附)?表\s*[Ss]?\d+(?:[.-]\d+)*[a-zA-Z]?|Table\s+[Ss]?\d+(?:[.-]\d+)*[a-zA-Z]?)\s*[:：.\s]\s*(.+)$",
        )
        .unwrap()
    });
    if text.chars().count() > 80 {
        return false;
    }
    let Some(caps) = re.captures(text) else {
        return false;
    };
    !looks_like_prose_reference(text, &caps[1])
}

fn is_figure_caption(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"^(?:(?:附)?图\s*[Ss]?\d+(?:[.-]\d+)*[a-zA-Z]?|Fig(?:ure)?\.?\s*[Ss]?\d+(?:[.-]\d+)*[a-zA-Z]?)\s*[:：.\s]\s*(.+)$",
        )
        .unwrap()
    });
    if text.chars().count() > 80 {
        return false;
    }
    let Some(caps) = re.captures(text) else {
        return false;
    };
    !looks_like_prose_reference(text, &caps[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_number_stripping_never_deletes_years_or_quantities() {
        let mut h_year = vec![InlineNode::plain("2026 年度工作总结")];
        assert!(!strip_heading_prefix_inlines(&mut h_year));
        assert_eq!(inlines_to_plain_text(&h_year), "2026 年度工作总结");

        let mut h_qty = vec![InlineNode::plain("3 个核心优化方向")];
        assert!(!strip_heading_prefix_inlines(&mut h_qty));
        assert_eq!(inlines_to_plain_text(&h_qty), "3 个核心优化方向");

        let mut h_sec = vec![InlineNode::plain("1.2 实验设置")];
        assert!(strip_heading_prefix_inlines(&mut h_sec));
        assert_eq!(inlines_to_plain_text(&h_sec), "实验设置");

        let mut h_cn = vec![InlineNode::plain("第一章 研究背景")];
        assert!(strip_heading_prefix_inlines(&mut h_cn));
        assert_eq!(inlines_to_plain_text(&h_cn), "研究背景");
    }

    #[test]
    fn caption_absorption_rejects_body_prose_references() {
        assert!(is_table_caption("表 1：不同模型延迟对比"));
        assert!(is_table_caption("Table 1. Latency Comparison"));
        assert!(!is_table_caption("表 1 展示了不同模型的延迟对比结果，可见本文方法最优。"));
        assert!(!is_table_caption("Table 1 shows the latency comparison across models."));
        assert!(is_figure_caption("图 2-1 系统架构图"));
        assert!(!is_figure_caption("图 2 给出了整体架构流程。"));
    }

    #[test]
    fn inline_code_purification_repairs_inverted_bold_and_cjk_prose_without_touching_real_code() {
        let mut stats = CleanStats::default();
        let doc = Document::new(vec![
            BlockNode::Paragraph {
                align: None,
                content: vec![
                    InlineNode::marked("能量守恒", vec![Mark::Code]),
                    InlineNode::marked("**核心结论**", vec![Mark::Code]),
                    InlineNode::marked("**max_iter**", vec![Mark::Code]),
                    InlineNode::marked("**核心结论**：详见表 1", vec![Mark::Code]),
                    InlineNode::marked("注意：**关键点** 与 ***难点***", vec![Mark::Code]),
                    InlineNode::marked("** 带空格加粗 **", vec![Mark::Code]),
                    InlineNode::marked("**38.8%**", vec![Mark::Code]),
                    InlineNode::marked("**.gmp**", vec![Mark::Code]),
                    InlineNode::marked("vec![1, 2]", vec![Mark::Code]),
                    InlineNode::marked("x**2 + y**3", vec![Mark::Code]),
                    InlineNode::marked("2 ** 3 + 4 ** 5", vec![Mark::Code]),
                    InlineNode::marked("a ** b + c ** d", vec![Mark::Code]),
                    InlineNode::marked("**kwargs", vec![Mark::Code]),
                    InlineNode::marked("foo(**a, **b)", vec![Mark::Code]),
                    InlineNode::marked("**/*.rs", vec![Mark::Code]),
                    InlineNode::marked("**/foo/**", vec![Mark::Code]),
                    InlineNode::marked("/** doc */", vec![Mark::Code]),
                    InlineNode::marked("src/中文目录/main.rs", vec![Mark::Code]),
                    InlineNode::marked("配置.json", vec![Mark::Code]),
                    InlineNode::marked("打印(x)", vec![Mark::Code]),
                ],
            },
            BlockNode::CodeBlock {
                language: Some("python".to_string()),
                code: "**能量守恒**".to_string(),
            },
        ]);

        let out = purify_semantics(doc, &CleanOptions::default(), &mut stats);
        assert_eq!(stats.cleaned_inline_codes, 8);

        let BlockNode::Paragraph { content, .. } = &out.content[0] else {
            panic!("expected paragraph");
        };
        // 1. CJK prose backticks stripped
        assert!(matches!(
            &content[0],
            InlineNode::Text { text, marks } if text == "能量守恒" && marks.is_empty()
        ));
        // 2. Inverted `**核心结论**` unwrapped to Bold without Code
        assert!(matches!(
            &content[1],
            InlineNode::Text { text, marks }
                if text == "核心结论" && marks.contains(&Mark::Bold) && !marks.contains(&Mark::Code)
        ));
        // 3. Inverted `**max_iter**` unwrapped to Bold + Code (real code identifier preserved!)
        assert!(matches!(
            &content[2],
            InlineNode::Text { text, marks }
                if text == "max_iter" && marks.contains(&Mark::Bold) && marks.contains(&Mark::Code)
        ));
        // 4. Partial bold `**核心结论**：详见表 1` split into Bold + plain prose without Code
        assert!(matches!(
            &content[3],
            InlineNode::Text { text, marks }
                if text == "核心结论" && marks.contains(&Mark::Bold) && !marks.contains(&Mark::Code)
        ));
        assert!(matches!(
            &content[4],
            InlineNode::Text { text, marks } if text == "：详见表 1" && marks.is_empty()
        ));
        // 5. Multiple + triple-star `注意：**关键点** 与 ***难点***`
        assert!(matches!(
            &content[5],
            InlineNode::Text { text, marks } if text == "注意：" && marks.is_empty()
        ));
        assert!(matches!(
            &content[6],
            InlineNode::Text { text, marks }
                if text == "关键点" && marks.contains(&Mark::Bold) && !marks.contains(&Mark::Code)
        ));
        assert!(matches!(
            &content[7],
            InlineNode::Text { text, marks } if text == " 与 " && marks.is_empty()
        ));
        assert!(matches!(
            &content[8],
            InlineNode::Text { text, marks }
                if text == "难点"
                    && marks.contains(&Mark::Bold)
                    && marks.contains(&Mark::Italic)
                    && !marks.contains(&Mark::Code)
        ));
        // 6. Spaced `** 带空格加粗 **` trimmed and bolded
        assert!(matches!(
            &content[9],
            InlineNode::Text { text, marks }
                if text == "带空格加粗" && marks.contains(&Mark::Bold) && !marks.contains(&Mark::Code)
        ));
        // 7. Numeric percentage `**38.8%**` and extension `**.gmp**` unwrapped to Bold + Code
        assert!(matches!(
            &content[10],
            InlineNode::Text { text, marks }
                if text == "38.8%" && marks.contains(&Mark::Bold) && marks.contains(&Mark::Code)
        ));
        assert!(matches!(
            &content[11],
            InlineNode::Text { text, marks }
                if text == ".gmp" && marks.contains(&Mark::Bold) && marks.contains(&Mark::Code)
        ));
        // 8..19. All 12 real code spans completely untouched
        for (idx, node) in content.iter().enumerate().skip(12) {
            assert!(
                matches!(node, InlineNode::Text { marks, .. } if marks.contains(&Mark::Code)),
                "index {idx} should keep Mark::Code: {node:?}"
            );
        }
        // Fenced CodeBlock completely untouched
        assert!(matches!(
            &out.content[1],
            BlockNode::CodeBlock { code, .. } if code == "**能量守恒**"
        ));
    }
}
