use crate::stage1_clipboard::decode_html_entities;
use crate::stage2_noise::{is_fence_closer, parse_fence_opener};
use crate::stage3_syntax::{
    is_md_table_candidate_row, is_md_table_separator, split_md_table_cells,
};
use lmdoc_ast::{
    BlockNode, CalloutKind, DiagramKind, Document, InlineNode, ListItem, Mark, TableCell, TableRow,
    TextAlign,
};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Stage 4: Resilient Markdown + rich HTML parser -> `lmdoc_ast::Document`.
///
/// Designed to degrade gracefully on any malformed LLM output without panicking or erroring,
/// while avoiding false inline mutations (currency `$`, intraword `*`/`_`, escaped punctuation,
/// and parenthesized URLs).
const MAX_BLOCK_DEPTH: usize = 32;
const MAX_INLINE_DEPTH: usize = 24;

type LinkDefMap = HashMap<String, (String, Option<String>)>;

struct ParseCtx<'a> {
    footnotes: &'a HashMap<String, String>,
    link_defs: &'a LinkDefMap,
}

pub fn parse_to_ast(input: &str) -> Document {
    let (body_lines, footnotes, link_defs) = extract_definitions(input);
    let ctx = ParseCtx {
        footnotes: &footnotes,
        link_defs: &link_defs,
    };
    parse_lines_to_ast(&body_lines, &ctx, 0)
}

fn extract_definitions(input: &str) -> (Vec<&str>, HashMap<String, String>, LinkDefMap) {
    static FN_DEF_RE: OnceLock<Regex> = OnceLock::new();
    static LINK_DEF_RE: OnceLock<Regex> = OnceLock::new();
    let fn_re = FN_DEF_RE.get_or_init(|| Regex::new(r"^\[\^([^\]]+)\]:\s*(.+)$").unwrap());
    let link_re = LINK_DEF_RE.get_or_init(|| {
        Regex::new(r#"^\[([^\]^][^\]]*)\]:\s*(?:<([^>]+)>|(\S+))(?:\s+(?:"([^"]*)"|'([^']*)'|\(([^)]*)\)))?\s*$"#)
            .unwrap()
    });

    let mut footnotes = HashMap::new();
    let mut link_defs: LinkDefMap = HashMap::new();
    let mut kept = Vec::new();
    let mut active_fence: Option<(u8, usize)> = None;

    for line in input.lines() {
        let trimmed = line.trim();
        if let Some((fc, flen)) = active_fence {
            if is_fence_closer(trimmed, fc, flen) {
                active_fence = None;
            }
            kept.push(line);
            continue;
        } else if let Some(fence) = parse_fence_opener(trimmed) {
            active_fence = Some(fence);
            kept.push(line);
            continue;
        }
        if let Some(cap) = fn_re.captures(trimmed) {
            footnotes.insert(cap[1].trim().to_string(), cap[2].trim().to_string());
            continue;
        }
        if let Some(cap) = link_re.captures(trimmed) {
            let id = cap[1].trim().to_ascii_lowercase();
            let url = cap
                .get(2)
                .or_else(|| cap.get(3))
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
            let title = cap
                .get(4)
                .or_else(|| cap.get(5))
                .or_else(|| cap.get(6))
                .map(|m| m.as_str().to_string())
                .filter(|t| !t.is_empty());
            if !id.is_empty() && !url.is_empty() {
                link_defs.entry(id).or_insert((url, title));
                continue;
            }
        }
        kept.push(line);
    }

    (kept, footnotes, link_defs)
}

fn parse_lines_to_ast(lines: &[&str], ctx: &ParseCtx<'_>, depth: usize) -> Document {
    if depth >= MAX_BLOCK_DEPTH {
        let plain = lines.join(" ");
        let trimmed = plain.trim();
        if trimmed.is_empty() {
            return Document::new(Vec::new());
        }
        return Document::new(vec![BlockNode::Paragraph {
            align: None,
            content: vec![InlineNode::plain(trimmed)],
        }]);
    }
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Manual page break markers
        if trimmed == r"\pagebreak"
            || trimmed == "<!-- pagebreak -->"
            || trimmed == "<<<PAGEBREAK>>>"
        {
            blocks.push(BlockNode::PageBreak);
            i += 1;
            continue;
        }

        // Non-pagebreak HTML comments <!-- ... --> (single or multi-line)
        if trimmed.starts_with("<!--") {
            while i < lines.len() {
                let done = lines[i].contains("-->");
                i += 1;
                if done {
                    break;
                }
            }
            continue;
        }

        // Thematic break (--- / *** / ___ / <hr>)
        if is_thematic_break(trimmed) || is_html_hr(trimmed) {
            i += 1;
            continue;
        }

        // Fenced code block (CommonMark ``` or ~~~ of any length >= 3)
        if let Some((fc, flen)) = parse_fence_opener(trimmed) {
            let lang = trimmed[flen..].trim();
            let language = if lang.is_empty() {
                None
            } else {
                Some(lang.to_string())
            };
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !is_fence_closer(lines[i].trim(), fc, flen) {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(BlockNode::CodeBlock {
                language,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // Display math block ($$ ... $$, including optional trailing CJK/ASCII punctuation like `$$。`)
        if trimmed.starts_with("$$") {
            let stripped_punct = trimmed.trim_end_matches(['。', '.', ',', '，', ';', '；']);
            if stripped_punct.len() > 4 && stripped_punct.ends_with("$$") {
                let latex = normalize_math_latex(stripped_punct[2..stripped_punct.len() - 2].trim());
                if !latex.is_empty() {
                    blocks.push(BlockNode::MathBlock { latex });
                }
                i += 1;
                continue;
            }
            // Look ahead for a closing `$$` so an unclosed `$$` never swallows the rest of the doc
            if has_closing_math_fence_ahead(&lines[i + 1..]) {
                i += 1;
                let mut math_lines = Vec::new();
                while i < lines.len()
                    && lines[i]
                        .trim()
                        .trim_end_matches(['。', '.', ',', '，', ';', '；'])
                        != "$$"
                {
                    math_lines.push(lines[i]);
                    i += 1;
                }
                if i < lines.len() {
                    i += 1;
                }
                let latex = normalize_math_latex(math_lines.join("\n").trim());
                if !latex.is_empty() {
                    blocks.push(BlockNode::MathBlock { latex });
                }
                continue;
            }
        }

        let lower_trimmed = trimmed.to_ascii_lowercase();

        // Embedded raw HTML <table>...</table>
        if lower_trimmed.starts_with("<table") {
            let mut html_buf = String::new();
            while i < lines.len() {
                html_buf.push_str(lines[i]);
                html_buf.push('\n');
                let done = lines[i].to_ascii_lowercase().contains("</table>");
                i += 1;
                if done {
                    break;
                }
            }
            if let Some(table) = parse_html_table(&html_buf, ctx) {
                blocks.push(table);
            }
            continue;
        }

        // Embedded raw HTML <svg ...>...</svg> -> Figure(DiagramKind::Svg)
        if lower_trimmed.starts_with("<svg") {
            let mut svg_buf = String::new();
            while i < lines.len() {
                svg_buf.push_str(lines[i]);
                svg_buf.push('\n');
                let done = lines[i].to_ascii_lowercase().contains("</svg>");
                i += 1;
                if done {
                    break;
                }
            }
            let svg_trimmed = svg_buf.trim().to_string();
            if !svg_trimmed.is_empty() {
                blocks.push(BlockNode::Figure {
                    src: None,
                    alt: None,
                    caption: None,
                    diagram_kind: Some(DiagramKind::Svg),
                    diagram_source: Some(svg_trimmed),
                    width_pct: None,
                    align: Some(TextAlign::Center),
                });
            }
            continue;
        }

        // Multi-line or captioned HTML <figure>...</figure>
        if lower_trimmed.starts_with("<figure") {
            let mut fig_buf = String::new();
            while i < lines.len() {
                fig_buf.push_str(lines[i]);
                fig_buf.push('\n');
                let done = lines[i].to_ascii_lowercase().contains("</figure>");
                i += 1;
                if done {
                    break;
                }
            }
            if let Some(fig_node) = parse_html_figure_block(&fig_buf) {
                blocks.push(fig_node);
                continue;
            }
        }

        // Non-thinking HTML <details><summary>...</summary>...</details> -> Callout(Note)
        if lower_trimmed.starts_with("<details") {
            let mut det_buf = String::new();
            while i < lines.len() {
                det_buf.push_str(lines[i]);
                det_buf.push('\n');
                let done = lines[i].to_ascii_lowercase().contains("</details>");
                i += 1;
                if done {
                    break;
                }
            }
            if let Some(callout) = parse_html_details_block(&det_buf, ctx, depth) {
                blocks.push(callout);
                continue;
            }
        }

        // Standalone HTML heading <h1>...</h1> .. <h6>...</h6>
        if let Some((level, align, inner)) = parse_html_heading_line(trimmed) {
            blocks.push(BlockNode::Heading {
                level,
                align,
                content: parse_inlines_ctx(&inner, ctx),
            });
            i += 1;
            continue;
        }

        // ATX Heading (# .. ####; clamp 5-6 to 4 per Schema)
        if let Some((level, rest)) = parse_heading_line(trimmed) {
            blocks.push(BlockNode::Heading {
                level,
                align: None,
                content: parse_inlines_ctx(rest, ctx),
            });
            i += 1;
            continue;
        }

        // Markdown Table (standard OR borderless)
        if i + 1 < lines.len()
            && is_md_table_candidate_row(trimmed)
            && is_md_table_separator(lines[i + 1].trim())
        {
            let header_line = trimmed;
            let sep_line = lines[i + 1].trim();
            let alignments = parse_table_alignments(sep_line);
            let mut rows = vec![TableRow {
                is_header: true,
                cells: parse_md_table_cells(header_line, &alignments, ctx),
            }];
            i += 2;
            while i < lines.len() && is_md_table_candidate_row(lines[i].trim()) {
                let t = lines[i].trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with("```") {
                    break;
                }
                rows.push(TableRow {
                    is_header: false,
                    cells: parse_md_table_cells(t, &alignments, ctx),
                });
                i += 1;
            }
            blocks.push(BlockNode::Table {
                caption: None,
                rows,
            });
            continue;
        }

        // Blockquote or Callout (> [!NOTE], > [!TIP], > [!WARNING], > [!IMPORTANT])
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('>') {
                let q = lines[i].trim().strip_prefix('>').unwrap_or("").trim_start();
                quote_lines.push(q);
                i += 1;
            }
            if let Some((kind, title, rest_lines)) = detect_callout(&quote_lines) {
                let inner = parse_lines_to_ast(&rest_lines, ctx, depth + 1).content;
                blocks.push(BlockNode::Callout {
                    kind,
                    title,
                    content: inner,
                });
            } else {
                let inner = parse_lines_to_ast(&quote_lines, ctx, depth + 1).content;
                blocks.push(BlockNode::Blockquote { content: inner });
            }
            continue;
        }

        // Unordered bullet list (supports arbitrary nested lists + task lists `- [ ]` / `- [x]`)
        if is_bullet_line(trimmed) {
            let base_indent = leading_indent(line);
            let (node, next_i) = parse_list_block(lines, i, base_indent, false, ctx, depth);
            blocks.push(node);
            i = next_i;
            continue;
        }

        // Ordered list (supports nested lists, `1. `, `1) `, and Chinese `1、`)
        if parse_ordered_line(trimmed).is_some() {
            let base_indent = leading_indent(line);
            let (node, next_i) = parse_list_block(lines, i, base_indent, true, ctx, depth);
            blocks.push(node);
            i = next_i;
            continue;
        }

        // Setext Heading (`Title\n===` or `Section\n---` when followed by underline)
        if i + 1 < lines.len()
            && !trimmed.starts_with('>')
            && !trimmed.starts_with('|')
            && !trimmed.starts_with('#')
        {
            let next_t = lines[i + 1].trim();
            if is_setext_underline(next_t, '=') {
                blocks.push(BlockNode::Heading {
                    level: 1,
                    align: None,
                    content: parse_inlines_ctx(trimmed, ctx),
                });
                i += 2;
                continue;
            }
            if is_setext_underline(next_t, '-') {
                blocks.push(BlockNode::Heading {
                    level: 2,
                    align: None,
                    content: parse_inlines_ctx(trimmed, ctx),
                });
                i += 2;
                continue;
            }
        }

        // Standalone Markdown/HTML/Reference image -> Figure
        if let Some(img) = parse_standalone_image(trimmed, ctx.link_defs) {
            blocks.push(BlockNode::Figure {
                src: Some(img.src),
                alt: if img.alt.is_empty() { None } else { Some(img.alt) },
                caption: None,
                diagram_kind: None,
                diagram_source: None,
                width_pct: img.width_pct,
                align: img.align,
            });
            i += 1;
            continue;
        }

        // Single-line aligned HTML <p align="...">...</p>, <div align="...">...</div>, <center>...</center>
        if let Some((align, inner)) = parse_html_aligned_block(trimmed) {
            blocks.push(BlockNode::Paragraph {
                align,
                content: parse_inlines_ctx(&inner, ctx),
            });
            i += 1;
            continue;
        }

        // Definition list (`Term\n: Definition`)
        if i + 1 < lines.len() && is_definition_line(lines[i + 1].trim()) {
            let mut content = parse_inlines_with_marks(trimmed, ctx, &[Mark::Bold], 0);
            i += 1;
            while i < lines.len() && is_definition_line(lines[i].trim()) {
                let def_text = lines[i]
                    .trim()
                    .strip_prefix(':')
                    .unwrap_or("")
                    .trim();
                content.push(InlineNode::HardBreak);
                content.extend(parse_inlines_ctx(def_text, ctx));
                i += 1;
            }
            blocks.push(BlockNode::Paragraph {
                align: None,
                content,
            });
            continue;
        }

        // Standard paragraph (preserving Markdown hard line breaks: two trailing spaces or trailing `\`)
        let mut para_lines: Vec<(&str, bool)> = Vec::new();
        while i < lines.len() {
            let raw_line = lines[i];
            let t = raw_line.trim();
            let tl = t.to_ascii_lowercase();
            if t.is_empty()
                || is_thematic_break(t)
                || is_html_hr(t)
                || t.starts_with("<!--")
                || t.starts_with('#')
                || parse_fence_opener(t).is_some()
                || (t.starts_with("$$") && (t.len() > 4 || has_closing_math_fence_ahead(&lines[i + 1..])))
                || t.starts_with('>')
                || is_bullet_line(t)
                || parse_ordered_line(t).is_some()
                || (i + 1 < lines.len()
                    && is_md_table_candidate_row(t)
                    && is_md_table_separator(lines[i + 1].trim()))
                || tl.starts_with("<table")
                || tl.starts_with("<svg")
                || tl.starts_with("<figure")
                || tl.starts_with("<details")
                || parse_html_heading_line(t).is_some()
                || parse_standalone_image(t, ctx.link_defs).is_some()
                || parse_html_aligned_block(t).is_some()
                || (!para_lines.is_empty() && is_definition_line(t))
                || (para_lines.is_empty() && i + 1 < lines.len() && is_definition_line(lines[i + 1].trim()))
            {
                break;
            }
            let hard_break = raw_line.ends_with("  ") || (t.ends_with('\\') && !t.ends_with(r"\\"));
            let cleaned = if t.ends_with('\\') && !t.ends_with(r"\\") {
                t[..t.len() - 1].trim_end()
            } else {
                t
            };
            para_lines.push((cleaned, hard_break));
            i += 1;
        }
        if !para_lines.is_empty() {
            let mut joined = String::new();
            for (idx, (seg, hard_break)) in para_lines.iter().enumerate() {
                joined.push_str(seg);
                if idx + 1 < para_lines.len() {
                    if *hard_break {
                        joined.push_str("<br>");
                    } else {
                        joined.push(' ');
                    }
                }
            }
            blocks.push(BlockNode::Paragraph {
                align: None,
                content: parse_inlines_ctx(&joined, ctx),
            });
        } else {
            blocks.push(BlockNode::Paragraph {
                align: None,
                content: parse_inlines_ctx(trimmed, ctx),
            });
            i += 1;
        }
    }

    Document::new(blocks)
}

fn has_closing_math_fence_ahead(following: &[&str]) -> bool {
    for l in following {
        let t = l.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            return false;
        }
        if t.trim_end_matches(['。', '.', ',', '，', ';', '；']) == "$$" {
            return true;
        }
    }
    false
}

fn is_thematic_break(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.chars().all(|c| c == '-')
            || compact.chars().all(|c| c == '*')
            || compact.chars().all(|c| c == '_'))
}

fn is_html_hr(trimmed: &str) -> bool {
    static HR_RE: OnceLock<Regex> = OnceLock::new();
    HR_RE
        .get_or_init(|| Regex::new(r"(?i)^<hr\b[^>]*/?>$").unwrap())
        .is_match(trimmed)
}

fn is_definition_line(trimmed: &str) -> bool {
    trimmed.starts_with(": ") || trimmed.starts_with(":\t")
}

fn parse_html_align_attr(attrs: &str) -> Option<TextAlign> {
    static ALIGN_RE: OnceLock<Regex> = OnceLock::new();
    let re = ALIGN_RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:align\s*=\s*["']?|text-align\s*:\s*)(left|center|right)"#).unwrap()
    });
    re.captures(attrs).map(|c| match c[1].to_ascii_lowercase().as_str() {
        "left" => TextAlign::Left,
        "right" => TextAlign::Right,
        _ => TextAlign::Center,
    })
}

fn parse_html_figure_block(html: &str) -> Option<BlockNode> {
    static CAP_RE: OnceLock<Regex> = OnceLock::new();
    static SVG_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_RE: OnceLock<Regex> = OnceLock::new();
    let cap_re =
        CAP_RE.get_or_init(|| Regex::new(r"(?is)<figcaption\b[^>]*>(.*?)</figcaption>").unwrap());
    let caption = cap_re.captures(html).map(|c| {
        let stripped = strip_all_html_tags(&c[1]);
        decode_html_entities(stripped.trim())
    }).filter(|s| !s.is_empty());

    let svg_re = SVG_RE.get_or_init(|| Regex::new(r"(?is)(<svg\b.*?</svg>)").unwrap());
    if let Some(svg_cap) = svg_re.captures(html) {
        return Some(BlockNode::Figure {
            src: None,
            alt: None,
            caption,
            diagram_kind: Some(DiagramKind::Svg),
            diagram_source: Some(svg_cap[1].trim().to_string()),
            width_pct: None,
            align: Some(TextAlign::Center),
        });
    }

    let img_re = IMG_RE.get_or_init(|| Regex::new(r"(?is)(<img\b[^>]*>)").unwrap());
    if let Some(img_cap) = img_re.captures(html) {
        if let Some(img) = parse_html_standalone_image(&img_cap[1]) {
            let outer_align = parse_html_align_attr(html);
            return Some(BlockNode::Figure {
                src: Some(img.src),
                alt: if img.alt.is_empty() { None } else { Some(img.alt) },
                caption,
                diagram_kind: None,
                diagram_source: None,
                width_pct: img.width_pct,
                align: img.align.or(outer_align),
            });
        }
    }
    None
}

fn parse_html_details_block(
    html: &str,
    ctx: &ParseCtx<'_>,
    depth: usize,
) -> Option<BlockNode> {
    static DET_RE: OnceLock<Regex> = OnceLock::new();
    static SUM_RE: OnceLock<Regex> = OnceLock::new();
    let det_re =
        DET_RE.get_or_init(|| Regex::new(r"(?is)<details\b[^>]*>(.*?)</details>").unwrap());
    let inner = det_re.captures(html).map(|c| c[1].to_string())?;
    let sum_re =
        SUM_RE.get_or_init(|| Regex::new(r"(?is)<summary\b[^>]*>(.*?)</summary>").unwrap());
    let title = sum_re.captures(&inner).map(|c| {
        let stripped = strip_all_html_tags(&c[1]);
        decode_html_entities(stripped.trim())
    }).filter(|s| !s.is_empty());
    let body = sum_re.replace(&inner, "").into_owned();
    let body_lines: Vec<&str> = body.lines().collect();
    let content = parse_lines_to_ast(&body_lines, ctx, depth + 1).content;
    if title.is_none() && content.is_empty() {
        return None;
    }
    Some(BlockNode::Callout {
        kind: CalloutKind::Note,
        title,
        content,
    })
}

fn parse_html_heading_line(trimmed: &str) -> Option<(u8, Option<TextAlign>, String)> {
    static H_RE: OnceLock<Regex> = OnceLock::new();
    let re = H_RE.get_or_init(|| {
        Regex::new(r"(?is)^<h([1-6])\b([^>]*)>(.*?)</h[1-6]>$").unwrap()
    });
    let caps = re.captures(trimmed)?;
    let level = caps[1].parse::<u8>().ok()?.clamp(1, 4);
    let align = parse_html_align_attr(&caps[2]);
    let inner = decode_html_entities(caps[3].trim());
    Some((level, align, inner))
}

fn parse_html_aligned_block(trimmed: &str) -> Option<(Option<TextAlign>, String)> {
    static BLOCK_RE: OnceLock<Regex> = OnceLock::new();
    let re = BLOCK_RE.get_or_init(|| {
        Regex::new(r"(?is)^<(p|div|center)\b([^>]*)>(.*?)</(?:p|div|center)>$").unwrap()
    });
    let caps = re.captures(trimmed)?;
    let tag = caps[1].to_ascii_lowercase();
    let attrs = &caps[2];
    let inner = caps[3].trim();
    if inner.to_ascii_lowercase().contains("<img") {
        return None;
    }
    let align = if tag == "center" {
        Some(TextAlign::Center)
    } else {
        parse_html_align_attr(attrs)
    };
    Some((align, decode_html_entities(inner)))
}

fn parse_heading_line(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some(((hashes as u8).min(4), rest.trim()));
        }
    }
    None
}

fn leading_indent(line: &str) -> usize {
    let mut cols = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => break,
        }
    }
    cols
}

fn is_setext_underline(trimmed: &str, ch: char) -> bool {
    trimmed.len() >= 3 && trimmed.chars().all(|c| c == ch)
}

fn is_bullet_line(trimmed: &str) -> bool {
    trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("+ ")
        || trimmed.starts_with("· ")
}

fn strip_bullet_prefix(trimmed: &str) -> &str {
    for prefix in ["- ", "* ", "+ ", "· "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    trimmed
}

fn normalize_task_checkbox(text: &str) -> String {
    if let Some(rest) = text.strip_prefix("[ ] ") {
        format!("☐ {rest}")
    } else if let Some(rest) = text.strip_prefix("[x] ").or_else(|| text.strip_prefix("[X] ")) {
        format!("☑ {rest}")
    } else {
        text.to_string()
    }
}

/// Recursively parses indentation-nested bullet and ordered lists (including mixed nesting & task lists).
fn parse_list_block(
    lines: &[&str],
    start_idx: usize,
    base_indent: usize,
    ordered: bool,
    ctx: &ParseCtx<'_>,
    depth: usize,
) -> (BlockNode, usize) {
    let mut items: Vec<ListItem> = Vec::new();
    let mut start_num = 1u32;
    let mut i = start_idx;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            let mut peek = i + 1;
            while peek < lines.len() && lines[peek].trim().is_empty() {
                peek += 1;
            }
            if peek < lines.len() {
                let next_indent = leading_indent(lines[peek]);
                let next_t = lines[peek].trim();
                if next_indent >= base_indent
                    && (is_bullet_line(next_t) || parse_ordered_line(next_t).is_some())
                {
                    i = peek;
                    continue;
                }
            }
            break;
        }

        let indent = leading_indent(line);
        if indent < base_indent {
            break;
        }

        if indent > base_indent && !items.is_empty() && depth + 1 < MAX_BLOCK_DEPTH {
            if is_bullet_line(trimmed) {
                let (child, next_i) = parse_list_block(lines, i, indent, false, ctx, depth + 1);
                if let Some(last) = items.last_mut() {
                    last.content.push(child);
                }
                i = next_i;
                continue;
            } else if parse_ordered_line(trimmed).is_some() {
                let (child, next_i) = parse_list_block(lines, i, indent, true, ctx, depth + 1);
                if let Some(last) = items.last_mut() {
                    last.content.push(child);
                }
                i = next_i;
                continue;
            }
            break;
        }

        if ordered {
            if let Some((num, text)) = parse_ordered_line(trimmed) {
                if items.is_empty() {
                    start_num = num;
                }
                items.push(ListItem::from_inlines(parse_inlines_ctx(text, ctx)));
                i += 1;
                continue;
            }
            break;
        } else if is_bullet_line(trimmed) {
            let raw = strip_bullet_prefix(trimmed);
            let normalized = normalize_task_checkbox(raw);
            items.push(ListItem::from_inlines(parse_inlines_ctx(&normalized, ctx)));
            i += 1;
            continue;
        } else {
            break;
        }
    }

    let node = if ordered {
        BlockNode::OrderedList {
            start: start_num,
            items,
        }
    } else {
        BlockNode::BulletList { items }
    };
    (node, i)
}

fn parse_ordered_line(trimmed: &str) -> Option<(u32, &str)> {
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let after = &trimmed[digits..];
    if let Some(rest) = after
        .strip_prefix(". ")
        .or_else(|| after.strip_prefix(") "))
        .or_else(|| after.strip_prefix("、"))
    {
        let num = trimmed[..digits].parse::<u32>().ok()?;
        return Some((num, rest.trim()));
    }
    None
}

fn detect_callout<'a>(lines: &[&'a str]) -> Option<(CalloutKind, Option<String>, Vec<&'a str>)> {
    let first = lines.first()?.trim();
    let after_open = first.strip_prefix("[!")?;
    let close = after_open.find(']')?;
    let tag = after_open[..close].trim().to_ascii_uppercase();
    let rest = &after_open[close + 1..];
    let kind = match tag.as_str() {
        "NOTE" | "INFO" | "SUMMARY" | "ABSTRACT" | "TLDR" | "EXAMPLE" | "QUOTE" | "QUESTION"
        | "FAQ" | "TODO" => CalloutKind::Note,
        "TIP" | "HINT" | "SUCCESS" | "CHECK" | "DONE" => CalloutKind::Tip,
        "WARNING" | "CAUTION" | "ATTENTION" | "DANGER" | "ERROR" | "BUG" => CalloutKind::Warning,
        "IMPORTANT" => CalloutKind::Important,
        _ => return None,
    };
    let title = {
        let t = rest.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    };
    Some((kind, title, lines[1..].to_vec()))
}

struct ParsedStandaloneImage {
    alt: String,
    src: String,
    width_pct: Option<u8>,
    align: Option<TextAlign>,
}

/// Parses standalone Markdown images (`![alt](url)`, `![alt](url "title")`, `![alt](<url>)`,
/// reference-style `![alt][ref]` / `![alt][]`, balanced parens in URLs, linked images
/// `[![alt](img)](href)`) and standalone HTML `<img>` / `<p align="..."><img></p>` blocks.
fn parse_standalone_image(trimmed: &str, link_defs: &LinkDefMap) -> Option<ParsedStandaloneImage> {
    if trimmed.starts_with("[![") {
        if let Some(inner_end) = trimmed.rfind("](") {
            if trimmed.ends_with(')') && inner_end > 1 {
                let inner = &trimmed[1..inner_end];
                if let Some(parsed) = parse_markdown_image_exact(inner) {
                    return Some(parsed);
                }
            }
        }
    }
    if trimmed.starts_with("![") {
        if let Some(parsed) = parse_markdown_image_exact(trimmed) {
            return Some(parsed);
        }
        if let Some(parsed) = parse_reference_image_exact(trimmed, link_defs) {
            return Some(parsed);
        }
    }
    if trimmed.starts_with('<') && trimmed.to_ascii_lowercase().contains("<img") {
        return parse_html_standalone_image(trimmed);
    }
    None
}

fn parse_reference_image_exact(s: &str, link_defs: &LinkDefMap) -> Option<ParsedStandaloneImage> {
    let rest = s.strip_prefix("![")?;
    let close_alt = rest.find(']')?;
    let alt = rest[..close_alt].trim();
    let after = &rest[close_alt + 1..];
    let ref_inner = after.strip_prefix('[')?.strip_suffix(']')?.trim();
    let lookup = if ref_inner.is_empty() {
        alt.to_ascii_lowercase()
    } else {
        ref_inner.to_ascii_lowercase()
    };
    let (url, _) = link_defs.get(&lookup)?;
    Some(ParsedStandaloneImage {
        alt: alt.to_string(),
        src: url.clone(),
        width_pct: None,
        align: None,
    })
}

fn parse_markdown_image_exact(s: &str) -> Option<ParsedStandaloneImage> {
    let rest = s.strip_prefix("![")?;
    let close_bracket = rest.find(']')?;
    let alt = rest[..close_bracket].trim().to_string();
    let after_bracket = &rest[close_bracket + 1..];
    let inner = after_bracket.strip_prefix('(')?.strip_suffix(')')?.trim();
    if inner.is_empty() {
        return None;
    }
    let src = if let Some(after_lt) = inner.strip_prefix('<') {
        let gt = after_lt.find('>')?;
        after_lt[..gt].trim().to_string()
    } else {
        let mut paren_depth = 0usize;
        let mut end = inner.len();
        for (idx, ch) in inner.char_indices() {
            match ch {
                '(' => paren_depth += 1,
                ')' => {
                    if paren_depth == 0 {
                        return None;
                    }
                    paren_depth -= 1;
                }
                ' ' | '\t' if paren_depth == 0 => {
                    end = idx;
                    break;
                }
                _ => {}
            }
        }
        if paren_depth != 0 {
            return None;
        }
        inner[..end].trim().to_string()
    };
    if src.is_empty() {
        return None;
    }
    Some(ParsedStandaloneImage {
        alt,
        src,
        width_pct: None,
        align: None,
    })
}

fn parse_html_standalone_image(trimmed: &str) -> Option<ParsedStandaloneImage> {
    static WRAP_IMG_RE: OnceLock<Regex> = OnceLock::new();
    static SRC_RE: OnceLock<Regex> = OnceLock::new();
    static ALT_RE: OnceLock<Regex> = OnceLock::new();
    static WIDTH_PCT_RE: OnceLock<Regex> = OnceLock::new();
    static ALIGN_RE: OnceLock<Regex> = OnceLock::new();

    let wrap_re = WRAP_IMG_RE.get_or_init(|| {
        Regex::new(
            r"(?is)^(?:<(?:p|div|center|figure)\b([^>]*)>\s*)?<img\b([^>]*)/?>(?:\s*</(?:p|div|center|figure)>)?$",
        )
        .unwrap()
    });
    let caps = wrap_re.captures(trimmed)?;
    let outer_attrs = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let img_attrs = caps.get(2).map(|m| m.as_str()).unwrap_or("");

    let src_re = SRC_RE.get_or_init(|| {
        Regex::new(r#"(?i)\bsrc\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#).unwrap()
    });
    let src_cap = src_re.captures(img_attrs)?;
    let raw_src = src_cap
        .get(1)
        .or_else(|| src_cap.get(2))
        .or_else(|| src_cap.get(3))
        .map(|m| decode_html_entities(m.as_str().trim()))?;
    if raw_src.is_empty() {
        return None;
    }

    let alt_re = ALT_RE.get_or_init(|| {
        Regex::new(r#"(?i)\balt\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap()
    });
    let alt = alt_re
        .captures(img_attrs)
        .and_then(|c| c.get(1).or_else(|| c.get(2)))
        .map(|m| decode_html_entities(m.as_str().trim()))
        .unwrap_or_default();

    let width_re = WIDTH_PCT_RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:width\s*=\s*["']?|width\s*:\s*)(\d{1,3})%"#).unwrap()
    });
    let width_pct = width_re
        .captures(img_attrs)
        .and_then(|c| c[1].parse::<u8>().ok())
        .map(|v| v.clamp(15, 100));

    let align_re = ALIGN_RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:align\s*=\s*["']?|text-align\s*:\s*)(left|center|right)"#).unwrap()
    });
    let align = align_re
        .captures(outer_attrs)
        .or_else(|| align_re.captures(img_attrs))
        .map(|c| match c[1].to_ascii_lowercase().as_str() {
            "left" => TextAlign::Left,
            "right" => TextAlign::Right,
            _ => TextAlign::Center,
        })
        .or_else(|| {
            if trimmed.to_ascii_lowercase().starts_with("<center") {
                Some(TextAlign::Center)
            } else {
                None
            }
        });

    Some(ParsedStandaloneImage {
        alt,
        src: raw_src,
        width_pct,
        align,
    })
}

fn parse_table_alignments(sep_line: &str) -> Vec<TextAlign> {
    split_md_table_cells(sep_line)
        .into_iter()
        .map(|cell| {
            let c = cell.trim();
            let left = c.starts_with(':');
            let right = c.ends_with(':');
            match (left, right) {
                (true, true) => TextAlign::Center,
                (false, true) => TextAlign::Right,
                _ => TextAlign::Left,
            }
        })
        .collect()
}

fn parse_md_table_cells(
    row_line: &str,
    alignments: &[TextAlign],
    ctx: &ParseCtx<'_>,
) -> Vec<TableCell> {
    split_md_table_cells(row_line)
        .into_iter()
        .enumerate()
        .map(|(idx, cell)| TableCell {
            colspan: 1,
            rowspan: 1,
            align: alignments.get(idx).copied().unwrap_or(TextAlign::Left),
            content: parse_inlines_ctx(cell.trim(), ctx),
        })
        .collect()
}

fn parse_html_table(html: &str, ctx: &ParseCtx<'_>) -> Option<BlockNode> {
    static CAPTION_RE: OnceLock<Regex> = OnceLock::new();
    static TR_RE: OnceLock<Regex> = OnceLock::new();
    static CELL_RE: OnceLock<Regex> = OnceLock::new();
    static COLSPAN_RE: OnceLock<Regex> = OnceLock::new();
    static ROWSPAN_RE: OnceLock<Regex> = OnceLock::new();
    static ALIGN_RE: OnceLock<Regex> = OnceLock::new();

    let cap_re = CAPTION_RE.get_or_init(|| Regex::new(r"(?is)<caption\b[^>]*>(.*?)</caption>").unwrap());
    let tr_re = TR_RE.get_or_init(|| Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap());
    let cell_re =
        CELL_RE.get_or_init(|| Regex::new(r"(?is)<(th|td)\b([^>]*)>(.*?)</(?:th|td)>").unwrap());
    let colspan_re =
        COLSPAN_RE.get_or_init(|| Regex::new(r#"(?i)colspan\s*=\s*["']?(\d+)"#).unwrap());
    let rowspan_re =
        ROWSPAN_RE.get_or_init(|| Regex::new(r#"(?i)rowspan\s*=\s*["']?(\d+)"#).unwrap());
    let align_re = ALIGN_RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:align\s*=\s*["']?|text-align\s*:\s*)(left|center|right)"#).unwrap()
    });

    let caption = cap_re.captures(html).map(|c| {
        let stripped = strip_all_html_tags(&c[1]);
        decode_html_entities(stripped.trim())
    });

    let mut rows = Vec::new();
    for tr_cap in tr_re.captures_iter(html) {
        let tr_inner = &tr_cap[1];
        let mut cells = Vec::new();
        let mut all_th = true;
        for cell_cap in cell_re.captures_iter(tr_inner) {
            let tag = cell_cap[1].to_ascii_lowercase();
            if tag != "th" {
                all_th = false;
            }
            let attrs = &cell_cap[2];
            let colspan = colspan_re
                .captures(attrs)
                .and_then(|c| c[1].parse::<u32>().ok())
                .unwrap_or(1)
                .max(1);
            let rowspan = rowspan_re
                .captures(attrs)
                .and_then(|c| c[1].parse::<u32>().ok())
                .unwrap_or(1)
                .max(1);
            let align = align_re
                .captures(attrs)
                .map(|c| match c[1].to_ascii_lowercase().as_str() {
                    "center" => TextAlign::Center,
                    "right" => TextAlign::Right,
                    _ => TextAlign::Left,
                })
                .unwrap_or(TextAlign::Left);

            let md_inner = html_cell_body_to_inline_md(&cell_cap[3]);
            cells.push(TableCell {
                colspan,
                rowspan,
                align,
                content: parse_inlines_ctx(&md_inner, ctx),
            });
        }
        if !cells.is_empty() {
            rows.push(TableRow {
                is_header: all_th,
                cells,
            });
        }
    }

    if rows.is_empty() {
        None
    } else {
        Some(BlockNode::Table { caption, rows })
    }
}

fn html_cell_body_to_inline_md(raw: &str) -> String {
    static STRONG_RE: OnceLock<Regex> = OnceLock::new();
    static EM_RE: OnceLock<Regex> = OnceLock::new();
    static CODE_RE: OnceLock<Regex> = OnceLock::new();
    static LINK_RE: OnceLock<Regex> = OnceLock::new();
    static LI_RE: OnceLock<Regex> = OnceLock::new();
    static P_CLOSE_RE: OnceLock<Regex> = OnceLock::new();
    static BR_RE: OnceLock<Regex> = OnceLock::new();
    static OTHER_TAG_RE: OnceLock<Regex> = OnceLock::new();

    let mut s = raw.to_string();
    let strong = STRONG_RE
        .get_or_init(|| Regex::new(r"(?is)<(?:strong|b)\b[^>]*>(.*?)</(?:strong|b)>").unwrap());
    s = strong.replace_all(&s, "**$1**").into_owned();

    let em = EM_RE.get_or_init(|| Regex::new(r"(?is)<(?:em|i)\b[^>]*>(.*?)</(?:em|i)>").unwrap());
    s = em.replace_all(&s, "*$1*").into_owned();

    static DEL_RE: OnceLock<Regex> = OnceLock::new();
    let del = DEL_RE.get_or_init(|| {
        Regex::new(r"(?is)<(?:del|s|strike)\b[^>]*>(.*?)</(?:del|s|strike)>").unwrap()
    });
    s = del.replace_all(&s, "~~$1~~").into_owned();

    static MARK_RE: OnceLock<Regex> = OnceLock::new();
    let mark = MARK_RE.get_or_init(|| Regex::new(r"(?is)<mark\b[^>]*>(.*?)</mark>").unwrap());
    s = mark.replace_all(&s, "==$1==").into_owned();

    let code = CODE_RE.get_or_init(|| Regex::new(r"(?is)<code\b[^>]*>(.*?)</code>").unwrap());
    s = code.replace_all(&s, "`$1`").into_owned();

    let link = LINK_RE
        .get_or_init(|| Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a>"#).unwrap());
    s = link.replace_all(&s, "[$2]($1)").into_owned();

    let li = LI_RE.get_or_init(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
    s = li.replace_all(&s, "• $1<br>").into_owned();

    let p_close = P_CLOSE_RE.get_or_init(|| Regex::new(r"(?i)</p>\s*<p\b[^>]*>").unwrap());
    s = p_close.replace_all(&s, "<br>").into_owned();

    let br = BR_RE.get_or_init(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
    s = br.replace_all(&s, "__LMDOC_BR__").into_owned();

    static SUP_O_RE: OnceLock<Regex> = OnceLock::new();
    static SUP_C_RE: OnceLock<Regex> = OnceLock::new();
    static SUB_O_RE: OnceLock<Regex> = OnceLock::new();
    static SUB_C_RE: OnceLock<Regex> = OnceLock::new();
    static U_O_RE: OnceLock<Regex> = OnceLock::new();
    static U_C_RE: OnceLock<Regex> = OnceLock::new();
    s = SUP_O_RE.get_or_init(|| Regex::new(r"(?i)<sup\b[^>]*>").unwrap()).replace_all(&s, "__LMDOC_SUP_O__").into_owned();
    s = SUP_C_RE.get_or_init(|| Regex::new(r"(?i)</sup>").unwrap()).replace_all(&s, "__LMDOC_SUP_C__").into_owned();
    s = SUB_O_RE.get_or_init(|| Regex::new(r"(?i)<sub\b[^>]*>").unwrap()).replace_all(&s, "__LMDOC_SUB_O__").into_owned();
    s = SUB_C_RE.get_or_init(|| Regex::new(r"(?i)</sub>").unwrap()).replace_all(&s, "__LMDOC_SUB_C__").into_owned();
    s = U_O_RE.get_or_init(|| Regex::new(r"(?i)<u\b[^>]*>").unwrap()).replace_all(&s, "__LMDOC_U_O__").into_owned();
    s = U_C_RE.get_or_init(|| Regex::new(r"(?i)</u>").unwrap()).replace_all(&s, "__LMDOC_U_C__").into_owned();

    let other = OTHER_TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    s = other.replace_all(&s, "").into_owned();
    s = decode_html_entities(s.trim());
    s = s
        .replace("__LMDOC_BR__", "<br>")
        .replace("__LMDOC_SUP_O__", "<sup>")
        .replace("__LMDOC_SUP_C__", "</sup>")
        .replace("__LMDOC_SUB_O__", "<sub>")
        .replace("__LMDOC_SUB_C__", "</sub>")
        .replace("__LMDOC_U_O__", "<u>")
        .replace("__LMDOC_U_C__", "</u>");

    while let Some(trimmed) = s.strip_suffix("<br>") {
        s = trimmed.trim_end().to_string();
    }
    s
}

fn strip_all_html_tags(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap())
        .replace_all(s, "")
        .into_owned()
}

/// Parses inline Markdown constructs recursively (nested marks + inline math, code, links, footnotes, HTML marks, `<br>`).
pub fn parse_inlines(input: &str, footnotes: &HashMap<String, String>) -> Vec<InlineNode> {
    let empty_defs = LinkDefMap::new();
    let ctx = ParseCtx {
        footnotes,
        link_defs: &empty_defs,
    };
    parse_inlines_with_marks(input, &ctx, &[], 0)
}

fn parse_inlines_ctx(input: &str, ctx: &ParseCtx<'_>) -> Vec<InlineNode> {
    parse_inlines_with_marks(input, ctx, &[], 0)
}

fn parse_inlines_with_marks(
    input: &str,
    ctx: &ParseCtx<'_>,
    inherited: &[Mark],
    depth: usize,
) -> Vec<InlineNode> {
    if depth >= MAX_INLINE_DEPTH {
        return if input.is_empty() {
            Vec::new()
        } else {
            vec![InlineNode::marked(input, inherited.to_vec())]
        };
    }
    let mut nodes = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut plain_buf = String::new();
    let inside_link = inherited.iter().any(|m| matches!(m, Mark::Link { .. }));

    let flush_plain = |buf: &mut String, out: &mut Vec<InlineNode>| {
        if !buf.is_empty() {
            out.push(InlineNode::marked(std::mem::take(buf), inherited.to_vec()));
        }
    };

    while i < bytes.len() {
        let rest = &input[i..];

        // CommonMark backslash escapes for ASCII punctuation
        if rest.starts_with('\\') && rest.len() >= 2 {
            let next = rest.as_bytes()[1];
            if matches!(
                next,
                b'$' | b'*' | b'`' | b'[' | b']' | b'~' | b'^' | b'=' | b'\\' | b'_' | b'<' | b'>'
                    | b'#' | b'+' | b'-' | b'.' | b'!' | b'(' | b')' | b'|' | b'{' | b'}'
            ) {
                plain_buf.push(next as char);
                i += 2;
                continue;
            }
        }

        // <br> / <br/> -> HardBreak
        if let Some(br_len) = match_br_tag(rest) {
            flush_plain(&mut plain_buf, &mut nodes);
            nodes.push(InlineNode::HardBreak);
            i += br_len;
            continue;
        }

        // Angle-bracket autolinks <https://...>, <http://...>, <mailto:...>
        if !inside_link && rest.starts_with('<') {
            if let Some((label, href, consumed)) = parse_autolink(rest) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut next_marks = inherited.to_vec();
                next_marks.push(Mark::Link { href, title: None });
                nodes.push(InlineNode::marked(label, next_marks));
                i += consumed;
                continue;
            }
        }

        // Inline HTML marks (<sup>, <sub>, <u>, <ins>, <strong>, <b>, <em>, <i>, <del>, <s>, <strike>, <code>, <kbd>, <mark>, <a>, <span style>, <font color>)
        if let Some((tag_mark, inner, consumed)) = parse_inline_html_mark(rest) {
            flush_plain(&mut plain_buf, &mut nodes);
            let mut next_marks = inherited.to_vec();
            next_marks.push(tag_mark);
            nodes.extend(parse_inlines_with_marks(inner, ctx, &next_marks, depth + 1));
            i += consumed;
            continue;
        }

        // Inline double-dollar math $$...$$ embedded inside a paragraph (common in PDF-to-MD OCR output)
        if let Some(after_dd) = rest.strip_prefix("$$") {
            if let Some(end) = after_dd.find("$$") {
                let raw_inner = after_dd[..end].trim();
                if !raw_inner.is_empty() && !raw_inner.contains('\n') {
                    let latex = normalize_math_latex(raw_inner);
                    if !latex.is_empty() {
                        flush_plain(&mut plain_buf, &mut nodes);
                        nodes.push(InlineNode::MathInline { latex });
                        i += 2 + end + 2;
                        continue;
                    }
                }
            }
        }

        // Inline math $...$ (with currency & CJK false-positive guards)
        if rest.starts_with('$') && !rest.starts_with("$$") {
            if let Some(end) = find_valid_inline_math_end(&rest[1..]) {
                let latex = normalize_math_latex(rest[1..1 + end].trim());
                if !latex.is_empty() {
                    flush_plain(&mut plain_buf, &mut nodes);
                    nodes.push(InlineNode::MathInline { latex });
                    i += 1 + end + 1;
                    continue;
                }
            }
        }

        // Inline code (`...` or multi-backtick ``...`` per CommonMark)
        if rest.starts_with('`') {
            let tick_len = rest.bytes().take_while(|&b| b == b'`').count();
            let delim = &rest[..tick_len];
            let after_ticks = &rest[tick_len..];
            if let Some(end) = after_ticks.find(delim) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut next_marks = inherited.to_vec();
                next_marks.push(Mark::Code);
                let code_body = &after_ticks[..end];
                let trimmed_code = if tick_len > 1
                    && code_body.starts_with(' ')
                    && code_body.ends_with(' ')
                    && code_body.len() >= 2
                {
                    &code_body[1..code_body.len() - 1]
                } else {
                    code_body
                };
                nodes.push(InlineNode::marked(trimmed_code, next_marks));
                i += tick_len + end + tick_len;
                continue;
            }
        }

        // Bold+Italic ***...*** (code/math-aware closing search)
        if let Some(after_bi) = rest.strip_prefix("***") {
            if let Some(end) = find_closing_delim(after_bi, "***") {
                if end > 0 {
                    flush_plain(&mut plain_buf, &mut nodes);
                    let mut next_marks = inherited.to_vec();
                    next_marks.push(Mark::Bold);
                    next_marks.push(Mark::Italic);
                    nodes.extend(parse_inlines_with_marks(&after_bi[..end], ctx, &next_marks, depth + 1));
                    i += 3 + end + 3;
                    continue;
                }
            }
        }

        // Bold **...** (code/math-aware closing search, recursively parses inner marks/math/code)
        if let Some(after_bold) = rest.strip_prefix("**") {
            if let Some(end) = find_closing_delim(after_bold, "**") {
                if end > 0 {
                    flush_plain(&mut plain_buf, &mut nodes);
                    let mut next_marks = inherited.to_vec();
                    next_marks.push(Mark::Bold);
                    nodes.extend(parse_inlines_with_marks(
                        &after_bold[..end],
                        ctx,
                        &next_marks,
                        depth + 1,
                    ));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }

        // Underscore Bold+Italic ___...___ (strict word-boundary guard)
        if let Some(after_ubi) = rest.strip_prefix("___") {
            let prev_is_word = i > 0
                && input[..i]
                    .chars()
                    .next_back()
                    .map(|c| c.is_ascii_alphanumeric() || c == '_')
                    .unwrap_or(false);
            if !prev_is_word && !after_ubi.starts_with(' ') {
                if let Some(end) = find_closing_delim(after_ubi, "___") {
                    let inner = &after_ubi[..end];
                    let next_is_word = after_ubi[end + 3..]
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_alphanumeric() || c == '_')
                        .unwrap_or(false);
                    if !inner.is_empty() && !inner.ends_with(' ') && !next_is_word {
                        flush_plain(&mut plain_buf, &mut nodes);
                        let mut next_marks = inherited.to_vec();
                        next_marks.push(Mark::Bold);
                        next_marks.push(Mark::Italic);
                        nodes.extend(parse_inlines_with_marks(inner, ctx, &next_marks, depth + 1));
                        i += 3 + end + 3;
                        continue;
                    }
                }
            }
        }

        // Underscore Bold __...__ (strict word-boundary guard so snake__case stays untouched)
        if let Some(after_ubold) = rest.strip_prefix("__") {
            let prev_is_word = i > 0
                && input[..i]
                    .chars()
                    .next_back()
                    .map(|c| c.is_ascii_alphanumeric() || c == '_')
                    .unwrap_or(false);
            if !prev_is_word && !after_ubold.starts_with(' ') && !after_ubold.starts_with('_') {
                if let Some(end) = find_closing_delim(after_ubold, "__") {
                    let inner = &after_ubold[..end];
                    let next_is_word = after_ubold[end + 2..]
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_alphanumeric() || c == '_')
                        .unwrap_or(false);
                    if !inner.is_empty() && !inner.ends_with(' ') && !next_is_word {
                        flush_plain(&mut plain_buf, &mut nodes);
                        let mut next_marks = inherited.to_vec();
                        next_marks.push(Mark::Bold);
                        nodes.extend(parse_inlines_with_marks(inner, ctx, &next_marks, depth + 1));
                        i += 2 + end + 2;
                        continue;
                    }
                }
            }
        }

        // Highlight ==...== (code/math-aware closing search)
        if let Some(after_hi) = rest.strip_prefix("==") {
            if let Some(end) = find_closing_delim(after_hi, "==") {
                if end > 0 {
                    flush_plain(&mut plain_buf, &mut nodes);
                    let mut next_marks = inherited.to_vec();
                    next_marks.push(Mark::Highlight {
                        color: "#FEF08A".to_string(),
                    });
                    nodes.extend(parse_inlines_with_marks(
                        &after_hi[..end],
                        ctx,
                        &next_marks,
                        depth + 1,
                    ));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }

        // Strikethrough ~~...~~ (code/math-aware closing search)
        if let Some(after_strike) = rest.strip_prefix("~~") {
            if let Some(end) = find_closing_delim(after_strike, "~~") {
                if end > 0 {
                    flush_plain(&mut plain_buf, &mut nodes);
                    let mut next_marks = inherited.to_vec();
                    next_marks.push(Mark::Strike);
                    nodes.extend(parse_inlines_with_marks(
                        &after_strike[..end],
                        ctx,
                        &next_marks,
                        depth + 1,
                    ));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }

        // Underscore italic _..._ (strict word-boundary guard so snake_case_var is NEVER mutated)
        if rest.starts_with('_') && !rest.starts_with("__") {
            let prev_char = if i > 0 {
                input[..i].chars().next_back()
            } else {
                None
            };
            let prev_is_word = prev_char
                .map(|c| c.is_ascii_alphanumeric() || c == '_')
                .unwrap_or(false);
            if !prev_is_word && !rest[1..].starts_with(' ') {
                if let Some(end) = find_closing_delim(&rest[1..], "_") {
                    let inner = &rest[1..1 + end];
                    let next_after = rest[1 + end + 1..].chars().next();
                    let next_is_word = next_after
                        .map(|c| c.is_ascii_alphanumeric() || c == '_')
                        .unwrap_or(false);
                    if !inner.is_empty() && !inner.ends_with(' ') && !next_is_word {
                        flush_plain(&mut plain_buf, &mut nodes);
                        let mut next_marks = inherited.to_vec();
                        next_marks.push(Mark::Italic);
                        nodes.extend(parse_inlines_with_marks(inner, ctx, &next_marks, depth + 1));
                        i += 1 + end + 1;
                        continue;
                    }
                }
            }
        }

        // Italic *...* (guards against intraword multiplication like `a*b + c*d`)
        if rest.starts_with('*') && !rest.starts_with("**") {
            let prev_char = if i > 0 {
                input[..i].chars().next_back()
            } else {
                None
            };
            let next_char = rest[1..].chars().next();
            let is_intraword_mul = prev_char.map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
                && next_char.map(|c| c.is_ascii_alphanumeric()).unwrap_or(false);

            if !is_intraword_mul && !rest[1..].starts_with(' ') {
                if let Some(end) = find_closing_delim(&rest[1..], "*") {
                    let inner = &rest[1..1 + end];
                    if !inner.is_empty() && !inner.ends_with(' ') {
                        flush_plain(&mut plain_buf, &mut nodes);
                        let mut next_marks = inherited.to_vec();
                        next_marks.push(Mark::Italic);
                        nodes.extend(parse_inlines_with_marks(inner, ctx, &next_marks, depth + 1));
                        i += 1 + end + 1;
                        continue;
                    }
                }
            }
        }

        // Footnote reference [^id]
        if let Some(after_fn) = rest.strip_prefix("[^") {
            if let Some(close) = after_fn.find(']') {
                let id = after_fn[..close].trim();
                if !id.is_empty() && !id.contains(' ') {
                    flush_plain(&mut plain_buf, &mut nodes);
                    let content = ctx.footnotes.get(id).cloned().unwrap_or_default();
                    nodes.push(InlineNode::Footnote {
                        id: id.to_string(),
                        content,
                    });
                    i += 2 + close + 1;
                    continue;
                }
            }
        }

        // Link [label](href "title") or reference link [label][ref] / [label][]
        if rest.starts_with('[') {
            if let Some((label, href, title, consumed)) = parse_inline_link(rest) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut next_marks = inherited.to_vec();
                next_marks.push(Mark::Link { href, title });
                nodes.extend(parse_inlines_with_marks(&label, ctx, &next_marks, depth + 1));
                i += consumed;
                continue;
            }
            if let Some((label, href, title, consumed)) = parse_reference_link(rest, ctx.link_defs) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut next_marks = inherited.to_vec();
                next_marks.push(Mark::Link { href, title });
                nodes.extend(parse_inlines_with_marks(&label, ctx, &next_marks, depth + 1));
                i += consumed;
                continue;
            }
        }

        // GFM bare URL autolink (https://... or http://...)
        if !inside_link && (rest.starts_with("https://") || rest.starts_with("http://")) {
            if let Some((url, consumed)) = parse_bare_url(rest) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut next_marks = inherited.to_vec();
                next_marks.push(Mark::Link {
                    href: url.clone(),
                    title: None,
                });
                nodes.push(InlineNode::marked(url, next_marks));
                i += consumed;
                continue;
            }
        }

        // Pandoc/LLM inline subscript `H~2~O` and superscript `x^2^` / `10^-6^` / `SO~4~^2-^`
        // Strictly guarded against Chinese numeric ranges (`20~30℃、40~60%`, `约~100~元`, `10~20~30`):
        // - `~sub~` requires ASCII letter / Greek / `)` / `]` / `^` predecessor (never CJK Han or digit)
        // - `^sup^` requires ASCII alnum / Greek / `)` / `]` / `~` predecessor (never CJK Han)
        // - inner text must be 1..=16 non-whitespace chars with no CJK/unit/currency punctuation
        if (rest.starts_with('~') && !rest.starts_with("~~")) || rest.starts_with('^') {
            let delim = rest.as_bytes()[0] as char;
            let prev_ok = i > 0
                && input[..i].chars().next_back().is_some_and(|c| {
                    let is_greek = ('\u{0370}'..='\u{03FF}').contains(&c);
                    if delim == '~' {
                        c.is_ascii_alphabetic() || is_greek || matches!(c, ')' | ']' | '^')
                    } else {
                        c.is_ascii_alphanumeric() || is_greek || matches!(c, ')' | ']' | '~')
                    }
                });
            if prev_ok {
                if let Some(rel_end) = rest[1..].find(delim) {
                    let inner = &rest[1..1 + rel_end];
                    let char_cnt = inner.chars().count();
                    let valid_inner = (1..=16).contains(&char_cnt)
                        && !inner.chars().any(|c| {
                            c.is_whitespace()
                                || matches!(c, '$' | '`' | '~' | '^' | '\n' | '%' | '°' | '℃' | '℉' | '¥' | '€' | '£')
                                || ('\u{3000}'..='\u{303F}').contains(&c)
                                || ('\u{4E00}'..='\u{9FFF}').contains(&c)
                                || ('\u{FF00}'..='\u{FFEF}').contains(&c)
                        });
                    if valid_inner {
                        flush_plain(&mut plain_buf, &mut nodes);
                        let mark = if delim == '^' {
                            Mark::Superscript
                        } else {
                            Mark::Subscript
                        };
                        let mut next_marks = inherited.to_vec();
                        if !next_marks.contains(&mark) {
                            next_marks.push(mark);
                        }
                        nodes.push(InlineNode::marked(inner, next_marks));
                        i += 1 + rel_end + 1;
                        continue;
                    }
                }
            }
        }

        // Decode standard HTML entities in raw Markdown prose (e.g. `&times;`, `&deg;`, `&le;`, `&nbsp;`, `&#8212;`)
        // outside inline code and math so Copy-Button Markdown / imported .md files never leak literal entities.
        if rest.starts_with('&') {
            if let Some(semi) = rest[1..rest.len().min(12)].find(';') {
                let entity = &rest[..=semi + 1];
                let body = &entity[1..entity.len() - 1];
                if !body.is_empty()
                    && body
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'#')
                {
                    let decoded = decode_html_entities(entity);
                    if decoded != entity {
                        plain_buf.push_str(&decoded);
                        i += entity.len();
                        continue;
                    }
                }
            }
        }

        let ch = rest.chars().next().unwrap();

        // Normalize LLM Unicode superscript/subscript glyphs (e.g. H₂O, Nd₂Fe₁₄B, SO₄²⁻, m/s²,
        // 10⁻⁶, Mₛ, Aᵀ, kᵦ) into native Mark::Superscript / Mark::Subscript runs so WYSIWYG, PDF,
        // and Word DOCX render them cleanly in the theme font instead of misaligned fallback glyphs.
        // Fast guard skips 100% of ASCII and CJK characters in O(1).
        if !ch.is_ascii() && !(0x3000..=0x9FFF).contains(&(ch as u32)) {
            if let Some(first_sup) = lmdoc_omml::unicode_superscript_to_text(ch) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut sup_text = String::from(first_sup);
                let mut adv = ch.len_utf8();
                while let Some(next_ch) = input[i + adv..].chars().next() {
                    if let Some(mapped) = lmdoc_omml::unicode_superscript_to_text(next_ch) {
                        sup_text.push_str(mapped);
                        adv += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let mut next_marks = inherited.to_vec();
                if !next_marks.contains(&Mark::Superscript) {
                    next_marks.push(Mark::Superscript);
                }
                nodes.push(InlineNode::marked(sup_text, next_marks));
                i += adv;
                continue;
            }
            if let Some(first_sub) = lmdoc_omml::unicode_subscript_to_text(ch) {
                flush_plain(&mut plain_buf, &mut nodes);
                let mut sub_text = String::from(first_sub);
                let mut adv = ch.len_utf8();
                while let Some(next_ch) = input[i + adv..].chars().next() {
                    if let Some(mapped) = lmdoc_omml::unicode_subscript_to_text(next_ch) {
                        sub_text.push_str(mapped);
                        adv += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let mut next_marks = inherited.to_vec();
                if !next_marks.contains(&Mark::Subscript) {
                    next_marks.push(Mark::Subscript);
                }
                nodes.push(InlineNode::marked(sub_text, next_marks));
                i += adv;
                continue;
            }
        }

        plain_buf.push(ch);
        i += ch.len_utf8();
    }

    flush_plain(&mut plain_buf, &mut nodes);
    nodes
}

/// Searches for a closing inline delimiter (`***`, `**`, `~~`, `*`, `==`, `_`, `__`, `___`) while skipping over
/// inline code spans (single or multi-backtick), valid inline math spans (`$...$` — never bare `$100`),
/// and backslash escapes.
fn find_closing_delim(s: &str, delim: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let rest = &s[i..];
        if let Some(after_bs) = rest.strip_prefix('\\') {
            if let Some(next_ch) = after_bs.chars().next() {
                i += 1 + next_ch.len_utf8();
                continue;
            }
        }
        // Skip entire single or multi-backtick inline code span if closed
        if bytes[i] == b'`' {
            let tick_len = rest.bytes().take_while(|&b| b == b'`').count();
            let code_delim = &rest[..tick_len];
            if let Some(end) = rest[tick_len..].find(code_delim) {
                i += tick_len + end + tick_len;
                continue;
            }
            i += tick_len;
            continue;
        }
        // Skip entire valid inline math span `$...$` (bare currency `$100` does NOT trap the scanner)
        if bytes[i] == b'$' && !rest.starts_with("$$") {
            if let Some(end) = find_valid_inline_math_end(&rest[1..]) {
                i += 1 + end + 1;
                continue;
            }
        }
        if rest.starts_with(delim) {
            return Some(i);
        }
        let ch = rest.chars().next()?;
        i += ch.len_utf8();
    }
    None
}

fn parse_autolink(s: &str) -> Option<(String, String, usize)> {
    let rest = s.strip_prefix('<')?;
    let gt = rest.find('>')?;
    let inner = &rest[..gt];
    if inner.contains(char::is_whitespace) || inner.contains('<') {
        return None;
    }
    if inner.starts_with("https://") || inner.starts_with("http://") {
        return Some((inner.to_string(), inner.to_string(), gt + 2));
    }
    if let Some(email) = inner.strip_prefix("mailto:") {
        if email.contains('@') && !email.is_empty() {
            return Some((email.to_string(), inner.to_string(), gt + 2));
        }
    }
    None
}

fn parse_bare_url(s: &str) -> Option<(String, usize)> {
    let mut end = 0usize;
    let mut paren_depth = 0usize;
    for (idx, ch) in s.char_indices() {
        if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '（' | '）' | '【' | '】' | '《' | '》') {
            break;
        }
        if ch == '(' {
            paren_depth += 1;
        } else if ch == ')' {
            if paren_depth == 0 {
                break;
            }
            paren_depth -= 1;
        }
        end = idx + ch.len_utf8();
    }
    let mut candidate = &s[..end];
    while let Some(last) = candidate.chars().next_back() {
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ']' | '。' | '，' | '；' | '！' | '？') {
            candidate = &candidate[..candidate.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    if candidate.len() <= "https://".len() {
        return None;
    }
    Some((candidate.to_string(), candidate.len()))
}

fn parse_inline_html_mark(s: &str) -> Option<(Mark, &str, usize)> {
    static HREF_RE: OnceLock<Regex> = OnceLock::new();
    static TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static COLOR_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static STYLE_BG_RE: OnceLock<Regex> = OnceLock::new();
    static STYLE_COLOR_RE: OnceLock<Regex> = OnceLock::new();

    if !s.starts_with('<') || s.starts_with("</") {
        return None;
    }
    let gt = s.find('>')?;
    let open_tag = &s[1..gt];
    if open_tag.ends_with('/') {
        return None;
    }
    let mut parts = open_tag.splitn(2, char::is_whitespace);
    let tag_name = parts.next().unwrap_or("").to_ascii_lowercase();
    let attrs = parts.next().unwrap_or("");

    let (close_lower, mark) = match tag_name.as_str() {
        "sup" => ("</sup>", Mark::Superscript),
        "sub" => ("</sub>", Mark::Subscript),
        "u" => ("</u>", Mark::Underline),
        "ins" => ("</ins>", Mark::Underline),
        "strong" => ("</strong>", Mark::Bold),
        "b" => ("</b>", Mark::Bold),
        "em" => ("</em>", Mark::Italic),
        "i" => ("</i>", Mark::Italic),
        "del" => ("</del>", Mark::Strike),
        "s" => ("</s>", Mark::Strike),
        "strike" => ("</strike>", Mark::Strike),
        "code" => ("</code>", Mark::Code),
        "kbd" => ("</kbd>", Mark::Code),
        "mark" => (
            "</mark>",
            Mark::Highlight {
                color: "#FEF08A".to_string(),
            },
        ),
        "a" => {
            let href_re = HREF_RE.get_or_init(|| {
                Regex::new(r#"(?i)\bhref\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#).unwrap()
            });
            let cap = href_re.captures(attrs)?;
            let href = cap
                .get(1)
                .or_else(|| cap.get(2))
                .or_else(|| cap.get(3))
                .map(|m| decode_html_entities(m.as_str().trim()))?;
            let title_re = TITLE_RE
                .get_or_init(|| Regex::new(r#"(?i)\btitle\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
            let title = title_re
                .captures(attrs)
                .and_then(|c| c.get(1).or_else(|| c.get(2)))
                .map(|m| decode_html_entities(m.as_str().trim()))
                .filter(|t| !t.is_empty());
            ("</a>", Mark::Link { href, title })
        }
        "font" => {
            let color_re = COLOR_ATTR_RE.get_or_init(|| {
                Regex::new(r#"(?i)\bcolor\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#).unwrap()
            });
            let cap = color_re.captures(attrs)?;
            let color = cap
                .get(1)
                .or_else(|| cap.get(2))
                .or_else(|| cap.get(3))
                .map(|m| m.as_str().trim().to_string())?;
            ("</font>", Mark::TextColor { color })
        }
        "span" => {
            let bg_re = STYLE_BG_RE.get_or_init(|| {
                Regex::new(r#"(?i)background(?:-color)?\s*:\s*([^;"']+)"#).unwrap()
            });
            let color_re = STYLE_COLOR_RE.get_or_init(|| {
                Regex::new(r#"(?i)(?:^|[;\s"'])color\s*:\s*([^;"']+)"#).unwrap()
            });
            if let Some(bg) = bg_re.captures(attrs) {
                (
                    "</span>",
                    Mark::Highlight {
                        color: bg[1].trim().to_string(),
                    },
                )
            } else {
                let col = color_re.captures(attrs)?;
                (
                    "</span>",
                    Mark::TextColor {
                        color: col[1].trim().to_string(),
                    },
                )
            }
        }
        _ => return None,
    };
    let after_open = &s[gt + 1..];
    let after_lower = after_open.to_ascii_lowercase();
    let end = after_lower.find(close_lower)?;
    Some((mark, &after_open[..end], gt + 1 + end + close_lower.len()))
}

fn match_br_tag(s: &str) -> Option<usize> {
    if !s.starts_with('<') {
        return None;
    }
    let prefix: String = s.chars().take(6).collect();
    let lower = prefix.to_ascii_lowercase();
    if lower.starts_with("<br />") {
        Some(6)
    } else if lower.starts_with("<br/>") {
        Some(5)
    } else if lower.starts_with("<br>") {
        Some(4)
    } else {
        None
    }
}

/// Applies strictly conservative LaTeX sanitization (over-escaped norms, glued macros, OCR
/// fullwidth operators outside `\text{...}`, prime double superscripts, legacy aliases,
/// unmatched `\left`/`\right`, and truncated trailing braces).
fn normalize_math_latex(raw: &str) -> String {
    lmdoc_omml::sanitize_latex(raw)
}

/// Returns true only when `bytes[pos]` is preceded by an ODD number of backslashes.
fn has_odd_preceding_backslashes(bytes: &[u8], pos: usize) -> bool {
    let mut count = 0usize;
    let mut idx = pos;
    while idx > 0 && bytes[idx - 1] == b'\\' {
        count += 1;
        idx -= 1;
    }
    count % 2 == 1
}

/// Finds the closing `$` for inline math while rejecting currency spans like `$100 to $200`
/// or Chinese prose like `预算$100，公式$a+b$`.
///
/// Also tolerates LLM space-padded inline math (`$ \alpha + \beta $`, `$ x_i = y_i $`) ONLY
/// when the trimmed content carries an unambiguous LaTeX signal and cannot be currency/prose.
fn find_valid_inline_math_end(after_open: &str) -> Option<usize> {
    let padded_open = after_open.starts_with(' ') || after_open.starts_with('\t');

    let mut offset = 0;
    while let Some(pos) = after_open[offset..].find('$') {
        let abs = offset + pos;
        let escaped = has_odd_preceding_backslashes(after_open.as_bytes(), abs);
        if !escaped {
            let candidate = &after_open[..abs];
            let padded_close = candidate.ends_with(' ') || candidate.ends_with('\t');
            let trimmed = candidate.trim();
            if trimmed.is_empty() {
                return None;
            }
            let has_latex_signal = trimmed.contains('\\')
                || trimmed.contains('=')
                || trimmed.contains('^')
                || trimmed.contains('_')
                || trimmed.contains('{')
                || trimmed.contains('}');
            let has_math_rel_op = trimmed.contains('<')
                || trimmed.contains('>')
                || trimmed.contains('+')
                || trimmed.contains('±')
                || trimmed.contains('×')
                || trimmed.contains('≤')
                || trimmed.contains('≥')
                || trimmed.contains('≠')
                || trimmed.contains('≈')
                || trimmed.contains('→');
            let starts_with_digit = trimmed.starts_with(|c: char| c.is_ascii_digit());
            let has_cjk = trimmed.chars().any(is_cjk_or_fullwidth_punct);
            let has_latex_text_cmd = trimmed.contains(r"\text")
                || trimmed.contains(r"\mathrm")
                || trimmed.contains(r"\operatorname");

            // Space-padded `$ ... $`: accept strong LaTeX signal OR simple math relations (`$ x > 0 $`,
            // `$ a + b $`) when non-digit start, no bare CJK prose, and not multi-word English prose.
            if padded_open || padded_close {
                let non_math_words = trimmed
                    .split_whitespace()
                    .filter(|w| {
                        w.len() >= 3
                            && w.bytes().all(|b| b.is_ascii_alphabetic())
                            && !matches!(
                                w.to_ascii_lowercase().as_str(),
                                "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "log" | "exp"
                                    | "lim" | "max" | "min" | "sup" | "inf" | "det" | "dim"
                                    | "ker" | "mod" | "gcd" | "lcm" | "arg" | "deg" | "var"
                                    | "cov" | "std" | "abs" | "sgn"
                            )
                    })
                    .count();
                if (has_latex_signal || (has_math_rel_op && non_math_words == 0))
                    && !starts_with_digit
                    && (!has_cjk || has_latex_text_cmd)
                {
                    return Some(abs);
                }
                return None;
            }

            let next_after_close = after_open[abs + 1..].chars().next();

            // Guard 1: `$19.99 to $49.99` (digit at start, digit after closing `$`, no LaTeX)
            if starts_with_digit
                && next_after_close.map(|c| c.is_ascii_digit()).unwrap_or(false)
                && !has_latex_signal
            {
                return None;
            }
            // Guard 2: `预算$100，公式$a+b$` (digit at start + CJK chars/punctuation, no LaTeX)
            if starts_with_digit && has_cjk && !has_latex_signal {
                return None;
            }
            return Some(abs);
        }
        offset = abs + 1;
    }
    None
}

fn is_cjk_or_fullwidth_punct(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3000..=0x303F | 0xFF00..=0xFFEF
    )
}

/// Parses `[label](href)`, `[label](href "title")`, and `[label](<href with spaces> "title")`,
/// supporting balanced brackets in `label` and balanced parentheses in `href`.
fn parse_inline_link(s: &str) -> Option<(String, String, Option<String>, usize)> {
    if !s.starts_with('[') {
        return None;
    }
    let mut bracket_depth = 0usize;
    let mut close_bracket = None;
    for (idx, ch) in s.char_indices() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => {
                if bracket_depth == 0 {
                    return None;
                }
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    if s[idx + 1..].starts_with('(') {
                        close_bracket = Some(idx);
                    }
                    break;
                }
            }
            '\n' => return None,
            _ => {}
        }
    }
    let close_bracket = close_bracket?;
    let label = &s[1..close_bracket];
    let after = &s[close_bracket + 2..];

    let mut depth = 1usize;
    let mut in_quote: Option<char> = None;
    let mut end_paren = None;
    for (idx, ch) in after.char_indices() {
        if let Some(q) = in_quote {
            if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' if depth == 1 => in_quote = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end_paren = Some(idx);
                    break;
                }
            }
            '\n' => return None,
            _ => {}
        }
    }
    let close_paren = end_paren?;
    let inner = after[..close_paren].trim();
    if inner.is_empty() {
        return None;
    }

    let (href, title) = if let Some(after_lt) = inner.strip_prefix('<') {
        let gt = after_lt.find('>')?;
        let url = after_lt[..gt].trim().to_string();
        let tail = after_lt[gt + 1..].trim();
        let title = parse_optional_link_title(tail);
        (url, title)
    } else {
        let mut p_depth = 0usize;
        let mut split_at = inner.len();
        for (idx, ch) in inner.char_indices() {
            match ch {
                '(' => p_depth += 1,
                ')' if p_depth > 0 => p_depth -= 1,
                ' ' | '\t' if p_depth == 0 => {
                    split_at = idx;
                    break;
                }
                _ => {}
            }
        }
        let url = inner[..split_at].trim().to_string();
        let tail = inner[split_at..].trim();
        if !tail.is_empty() && !(tail.starts_with('"') || tail.starts_with('\'')) {
            return None;
        }
        let title = parse_optional_link_title(tail);
        (url, title)
    };

    if href.is_empty() {
        return None;
    }
    let consumed = close_bracket + 2 + close_paren + 1;
    Some((label.to_string(), href, title, consumed))
}

fn parse_optional_link_title(tail: &str) -> Option<String> {
    if tail.len() >= 2
        && ((tail.starts_with('"') && tail.ends_with('"'))
            || (tail.starts_with('\'') && tail.ends_with('\'')))
    {
        let t = tail[1..tail.len() - 1].trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    None
}

/// Parses reference-style links `[label][ref]` or `[label][]`.
fn parse_reference_link(
    s: &str,
    link_defs: &LinkDefMap,
) -> Option<(String, String, Option<String>, usize)> {
    if link_defs.is_empty() || !s.starts_with('[') {
        return None;
    }
    let mut bracket_depth = 0usize;
    let mut close_bracket = None;
    for (idx, ch) in s.char_indices() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => {
                if bracket_depth == 0 {
                    return None;
                }
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    close_bracket = Some(idx);
                    break;
                }
            }
            '\n' => return None,
            _ => {}
        }
    }
    let close_bracket = close_bracket?;
    let label = &s[1..close_bracket];
    let after = &s[close_bracket + 1..];
    if let Some(after_open) = after.strip_prefix('[') {
        let close_ref = after_open.find(']')?;
        let ref_id = after_open[..close_ref].trim();
        let key = if ref_id.is_empty() {
            label.trim().to_ascii_lowercase()
        } else {
            ref_id.to_ascii_lowercase()
        };
        let (href, title) = link_defs.get(&key)?;
        let consumed = close_bracket + 1 + 1 + close_ref + 1;
        return Some((label.to_string(), href.clone(), title.clone(), consumed));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn currency_before_math_in_chinese_prose_does_not_corrupt_formula() {
        let nodes = parse_inlines("预算$100，公式$a+b$。", &HashMap::new());
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::MathInline { latex } if latex == "a+b"
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, .. } if text.contains("预算$100，公式")
        )));
    }

    #[test]
    fn intraword_multiplication_and_bold_with_inline_code_and_wiki_links_parse_cleanly() {
        let nodes = parse_inlines(
            r"计算 a*b + c*d，**注意 `x**y` 写法**，参考 [维基](https://en.wikipedia.org/wiki/Rust_(programming_language))。",
            &HashMap::new(),
        );
        // Intraword `a*b + c*d` stays literal text, not italic
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text.contains("a*b + c*d") && !marks.contains(&Mark::Italic)
        )));
        // Bold wraps `x**y` code without breaking early
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "x**y" && marks.contains(&Mark::Code) && marks.contains(&Mark::Bold)
        )));
        // Wikipedia URL with balanced parentheses preserved intact
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "维基" && marks.iter().any(|m| matches!(
                m,
                Mark::Link { href, .. } if href == "https://en.wikipedia.org/wiki/Rust_(programming_language)"
            ))
        )));
    }

    #[test]
    fn parses_nested_mixed_lists_task_lists_highlight_and_underscore_italic() {
        let md = concat!(
            "- [x] 已完成主任务\n",
            "  - 子项 A\n",
            "    1. 三级步骤一\n",
            "- [ ] 待办任务，==重点高亮== 与 _斜体_ 以及 snake_case_var",
        );
        let doc = parse_to_ast(md);
        assert_eq!(doc.content.len(), 1);
        if let BlockNode::BulletList { items } = &doc.content[0] {
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].content.len(), 2);
            if let BlockNode::BulletList { items: lvl2 } = &items[0].content[1] {
                assert_eq!(lvl2[0].content.len(), 2);
                assert!(matches!(lvl2[0].content[1], BlockNode::OrderedList { .. }));
            } else {
                panic!("expected nested BulletList");
            }
            if let BlockNode::Paragraph { content, .. } = &items[1].content[0] {
                assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, .. } if text.contains("☐ 待办任务"))));
                assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "重点高亮" && marks.iter().any(|m| matches!(m, Mark::Highlight { .. })))));
                assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "斜体" && marks.contains(&Mark::Italic))));
                assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text.contains("snake_case_var") && !marks.contains(&Mark::Italic))));
            } else {
                panic!("expected Paragraph in second list item");
            }
        } else {
            panic!("expected top-level BulletList");
        }
    }

    #[test]
    fn repairs_over_escaped_norm_delimiters_and_even_backslash_before_dollar() {
        let md = r"误差 $\left\\\\\\\\\\\\|\sum_i V_i - V_{\mathrm{domain}}\right\\\\\\\\\\\\|$ 与 $x \\$。";
        let nodes = parse_inlines(md, &HashMap::new());
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::MathInline { latex }
                if latex == r"\left\|\sum_i V_i - V_{\mathrm{domain}}\right\|"
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::MathInline { latex } if latex == r"x \\"
        )));
    }

    #[test]
    fn adversarial_backslash_cjk_deep_nesting_and_long_cjk_br_never_panic() {
        // 1. Backslash immediately before multi-byte CJK inside bold (previously panicked on char boundary)
        let nodes = parse_inlines(r"**测试\中文内容**正常文本", &HashMap::new());
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text.contains("中文") && marks.contains(&Mark::Bold)
        )));

        // 2. Deeply nested blockquotes (> 100 levels) must not stack overflow
        let deep_quote = format!("{}深层引用内容", "> ".repeat(120));
        let doc = parse_to_ast(&deep_quote);
        assert!(!doc.content.is_empty());

        // 3. Long CJK paragraph with <br> tag (previously O(N^2) allocation)
        let long_cjk = format!("{}<br>{}", "中文测试段落".repeat(500), "后续段落");
        let parsed = parse_inlines(&long_cjk, &HashMap::new());
        assert!(parsed.iter().any(|n| matches!(n, InlineNode::HardBreak)));
    }

    #[test]
    fn bold_wrapping_bare_currency_and_markdown_hard_breaks_and_nested_fences_parse_cleanly() {
        let nodes = parse_inlines("**价格 $100 以上**支持优惠", &HashMap::new());
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "价格 $100 以上" && marks.contains(&Mark::Bold)
        )));

        let doc = parse_to_ast("第一行  \n第二行\n\n````markdown\n```rust\nfn x() {}\n```\n````");
        assert_eq!(doc.content.len(), 2);
        if let BlockNode::Paragraph { content, .. } = &doc.content[0] {
            assert!(content.iter().any(|n| matches!(n, InlineNode::HardBreak)));
        } else {
            panic!("expected paragraph with hard break");
        }
        if let BlockNode::CodeBlock { language, code } = &doc.content[1] {
            assert_eq!(language.as_deref(), Some("markdown"));
            assert!(code.contains("```rust"));
        } else {
            panic!("expected outer markdown code block");
        }
    }

    #[test]
    fn parses_standalone_markdown_linked_and_html_images_with_layout_attrs() {
        let md = concat!(
            "![示例图](assets/a_(1).png \"title\")\n\n",
            "[![徽章](assets/badge.webp)](assets/target.html)\n\n",
            "<p align=\"right\"><img src=\"assets/fig.jpg\" alt=\"示意图\" width=\"60%\"></p>\n",
        );
        let doc = parse_to_ast(md);
        assert_eq!(doc.content.len(), 3);
        match &doc.content[0] {
            BlockNode::Figure { src, alt, width_pct, align, .. } => {
                assert_eq!(src.as_deref(), Some("assets/a_(1).png"));
                assert_eq!(alt.as_deref(), Some("示例图"));
                assert_eq!(*width_pct, None);
                assert_eq!(*align, None);
            }
            other => panic!("expected Figure 0, got {other:?}"),
        }
        match &doc.content[1] {
            BlockNode::Figure { src, alt, .. } => {
                assert_eq!(src.as_deref(), Some("assets/badge.webp"));
                assert_eq!(alt.as_deref(), Some("徽章"));
            }
            other => panic!("expected Figure 1, got {other:?}"),
        }
        match &doc.content[2] {
            BlockNode::Figure { src, alt, width_pct, align, .. } => {
                assert_eq!(src.as_deref(), Some("assets/fig.jpg"));
                assert_eq!(alt.as_deref(), Some("示意图"));
                assert_eq!(*width_pct, Some(60));
                assert_eq!(*align, Some(TextAlign::Right));
            }
            other => panic!("expected Figure 2, got {other:?}"),
        }
    }

    #[test]
    fn parses_reference_links_images_autolinks_underscore_bold_and_def_lists() {
        let md = concat!(
            "参考 [官方文档][docs]、[带标题](https://example.com/a \"说明\")、<https://rust-lang.org> 以及 https://github.com/rust-lang/rust。\n\n",
            "这是 __双下划线加粗__ 与 ___三下划线粗斜体___，保留 snake__case_var。\n\n",
            "![架构图][arch]\n\n",
            "术语A\n",
            ": 这是定义内容\n\n",
            "[docs]: https://doc.rust-lang.org \"Rust Docs\"\n",
            "[arch]: https://example.com/arch.png\n",
        );
        let doc = parse_to_ast(md);
        assert_eq!(doc.content.len(), 4);
        if let BlockNode::Paragraph { content, .. } = &doc.content[0] {
            assert!(content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks } if text == "官方文档" && marks.iter().any(|m| matches!(m, Mark::Link { href, title } if href == "https://doc.rust-lang.org" && title.as_deref() == Some("Rust Docs")))
            )));
            assert!(content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks } if text == "带标题" && marks.iter().any(|m| matches!(m, Mark::Link { href, title } if href == "https://example.com/a" && title.as_deref() == Some("说明")))
            )));
            assert!(content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks } if text == "https://rust-lang.org" && marks.iter().any(|m| matches!(m, Mark::Link { .. }))
            )));
            assert!(content.iter().any(|n| matches!(
                n,
                InlineNode::Text { text, marks } if text == "https://github.com/rust-lang/rust" && marks.iter().any(|m| matches!(m, Mark::Link { .. }))
            )));
        } else {
            panic!("expected Paragraph 0");
        }
        if let BlockNode::Paragraph { content, .. } = &doc.content[1] {
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "双下划线加粗" && marks.contains(&Mark::Bold))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "三下划线粗斜体" && marks.contains(&Mark::Bold) && marks.contains(&Mark::Italic))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text.contains("snake__case_var") && !marks.contains(&Mark::Bold))));
        } else {
            panic!("expected Paragraph 1");
        }
        assert!(matches!(&doc.content[2], BlockNode::Figure { src: Some(s), .. } if s == "https://example.com/arch.png"));
        if let BlockNode::Paragraph { content, .. } = &doc.content[3] {
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "术语A" && marks.contains(&Mark::Bold))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::HardBreak)));
        } else {
            panic!("expected definition list Paragraph");
        }
    }

    #[test]
    fn parses_rich_html_blocks_svg_figure_details_and_inline_html_marks() {
        let md = concat!(
            "<!-- hidden comment -->\n",
            "<h2 align=\"center\">HTML 标题</h2>\n\n",
            "<p align=\"right\">含 <strong>加粗</strong>、<del>删除</del>、<kbd>Ctrl+S</kbd>、<mark>高亮</mark>、<span style=\"color:#e11d48\">红字</span> 与 <a href=\"https://example.com\">链接</a></p>\n\n",
            "<hr/>\n\n",
            "<svg width=\"120\" height=\"40\"><rect width=\"120\" height=\"40\" fill=\"#2563eb\"/></svg>\n\n",
            "<figure>\n",
            "  <img src=\"https://example.com/chart.png\" alt=\"图表\" width=\"75%\">\n",
            "  <figcaption>图 1：性能对比</figcaption>\n",
            "</figure>\n\n",
            "<details>\n",
            "  <summary>补充说明</summary>\n",
            "  折叠块内的正文内容。\n",
            "</details>\n",
        );
        let doc = parse_to_ast(md);
        assert_eq!(doc.content.len(), 5);
        assert!(matches!(&doc.content[0], BlockNode::Heading { level: 2, align: Some(TextAlign::Center), .. }));
        if let BlockNode::Paragraph { align, content } = &doc.content[1] {
            assert_eq!(*align, Some(TextAlign::Right));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "加粗" && marks.contains(&Mark::Bold))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "删除" && marks.contains(&Mark::Strike))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "Ctrl+S" && marks.contains(&Mark::Code))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "高亮" && marks.iter().any(|m| matches!(m, Mark::Highlight { .. })))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "红字" && marks.iter().any(|m| matches!(m, Mark::TextColor { color } if color == "#e11d48")))));
            assert!(content.iter().any(|n| matches!(n, InlineNode::Text { text, marks } if text == "链接" && marks.iter().any(|m| matches!(m, Mark::Link { href, .. } if href == "https://example.com")))));
        } else {
            panic!("expected aligned HTML Paragraph");
        }
        assert!(matches!(&doc.content[2], BlockNode::Figure { diagram_kind: Some(DiagramKind::Svg), .. }));
        assert!(matches!(&doc.content[3], BlockNode::Figure { src: Some(s), caption: Some(c), width_pct: Some(75), .. } if s == "https://example.com/chart.png" && c == "图 1：性能对比"));
        assert!(matches!(&doc.content[4], BlockNode::Callout { kind: CalloutKind::Note, title: Some(t), .. } if t == "补充说明"));
    }

    #[test]
    fn parses_inline_double_dollar_and_sanitizes_pdf_ocr_formulas() {
        let md = r"由 PDF 转换得到的行内公式 $$\mathbf{\deltaH} ＝ f'^2$$ 以及 $x + \frac{1}{2$。";
        let nodes = parse_inlines(md, &HashMap::new());
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::MathInline { latex } if latex == r"\mathbf{\delta H} = {f'}^2"
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::MathInline { latex } if latex == r"x + \frac{1}{2}"
        )));
    }

    #[test]
    fn normalizes_llm_unicode_superscripts_and_subscripts_in_prose_and_preserves_exclusions() {
        let md = "Nd₂Fe₁₄B 与 SO₄²⁻，速度 9.8 m/s²，系数 10⁻⁶，磁化强度 Mₛ，矩阵 Aᵀ，常数 kᵦ，**H₂O**，`x² + H₂O`，温度 45°C / 90°，商标 LMDoc™。";
        let nodes = parse_inlines(md, &HashMap::new());

        // Subscripts converted to native Mark::Subscript
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "14" && marks.contains(&Mark::Subscript)
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "4" && marks.contains(&Mark::Subscript)
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "s" && marks.contains(&Mark::Subscript)
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "β" && marks.contains(&Mark::Subscript)
        )));

        // Superscripts converted to native Mark::Superscript
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "2-" && marks.contains(&Mark::Superscript)
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "-6" && marks.contains(&Mark::Superscript)
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks } if text == "T" && marks.contains(&Mark::Superscript)
        )));

        // Bold inheritance on **H₂O**
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks }
                if text == "2" && marks.contains(&Mark::Bold) && marks.contains(&Mark::Subscript)
        )));

        // Inline code must NOT be mutated
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks }
                if text == "x² + H₂O" && marks.contains(&Mark::Code) && !marks.contains(&Mark::Superscript) && !marks.contains(&Mark::Subscript)
        )));

        // Degree sign and trademark stay literal plain text
        assert!(nodes.iter().any(|n| matches!(
            n,
            InlineNode::Text { text, marks }
                if text.contains("45°C / 90°") && text.contains("LMDoc™") && marks.is_empty()
        )));
    }
}
