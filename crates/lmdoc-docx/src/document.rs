use crate::media::{EmbeddedMedia, emit_inline_drawing, load_image_from_data_uri, load_local_image};
use crate::styles::{escape_attr, escape_text, pt_to_eighths, pt_to_half_pt};
use lmdoc_ast::{
    BlockNode, CalloutKind, DiagramKind, Document, InlineNode, Mark, TableRow, TextAlign,
    inlines_to_plain_text,
};
use lmdoc_omml::{OmmlOptions, OmmlResult, compile_latex};
use lmdoc_theme::{NumberingFormat, PaperSpec, ThemeSpec};
use std::path::Path;

/// Dynamic sidecar resources collected while emitting `word/document.xml`.
#[derive(Debug, Default)]
pub struct EmittedDocument {
    pub document_xml: String,
    pub hyperlinks: Vec<(String, String)>, // (rId, target URL)
    pub footnotes: Vec<(u32, String)>,     // (footnote id >= 1, content)
    pub media: Vec<EmbeddedMedia>,
    pub ordered_lists: Vec<(u32, u32)>,    // (numId >= 10, start >= 1)
    pub has_header: bool,
    pub has_footer: bool,
}

struct EmitCtx<'a> {
    theme: &'a ThemeSpec,
    base_dir: Option<&'a Path>,
    next_rel_id: usize,
    next_ordered_num_id: u32,
    active_ordered_num_id: Option<u32>,
    ordered_lists: Vec<(u32, u32)>,
    min_heading_level: u8,
    heading_counters: [u32; 4],
    list_depth: u32,
    block_depth: u32,
    hyperlinks: Vec<(String, String)>,
    footnotes: Vec<(u32, String)>,
    media: Vec<EmbeddedMedia>,
}

impl<'a> EmitCtx<'a> {
    fn new(theme: &'a ThemeSpec, base_dir: Option<&'a Path>, min_heading_level: u8) -> Self {
        Self {
            theme,
            base_dir,
            // rId1..rId6 reserved for styles, numbering, settings, footnotes, header, footer
            next_rel_id: 10,
            next_ordered_num_id: 10,
            active_ordered_num_id: None,
            ordered_lists: Vec::new(),
            min_heading_level: min_heading_level.clamp(1, 4),
            heading_counters: [0; 4],
            list_depth: 0,
            block_depth: 0,
            hyperlinks: Vec::new(),
            footnotes: Vec::new(),
            media: Vec::new(),
        }
    }

    fn alloc_rel_id(&mut self) -> String {
        let id = format!("rId{}", self.next_rel_id);
        self.next_rel_id += 1;
        id
    }

    fn next_heading_prefix(&mut self, level: u8) -> String {
        let raw_idx = (level.clamp(1, 4) - 1) as usize;
        let shift = (self.min_heading_level.clamp(1, 4) - 1) as usize;
        let eff_idx = raw_idx.saturating_sub(shift);
        self.heading_counters[eff_idx] += 1;
        for lower in &mut self.heading_counters[eff_idx + 1..] {
            *lower = 0;
        }

        let fmt = self.theme.headings[raw_idx].numbering_format;
        match fmt {
            NumberingFormat::None => String::new(),
            NumberingFormat::Decimal => {
                let parts: Vec<String> = self.heading_counters[..=eff_idx]
                    .iter()
                    .map(|n| (*n).max(1).to_string())
                    .collect();
                format!("{} ", parts.join("."))
            }
            NumberingFormat::ChineseSection => {
                let n = self.heading_counters[eff_idx];
                match eff_idx {
                    0 => format!("{}、", to_chinese_numeral(n)),
                    1 => format!("（{}）", to_chinese_numeral(n)),
                    2 => format!("{n}. "),
                    _ => format!("（{n}）"),
                }
            }
        }
    }
}

fn is_cjk_numeral(c: char) -> bool {
    matches!(c, '一' | '二' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '百' | '千' | '万' | '零' | '〇')
}

fn is_circled_number(c: char) -> bool {
    ('\u{2460}'..='\u{2473}').contains(&c)
}

fn is_heading_sep(c: char) -> bool {
    matches!(c, '.' | '．' | ')' | '）' | '、' | ':' | '：' | '-' | '—') || c.is_whitespace()
}

/// Mirrors `shouldSkipHeadingNumbering` in the WYSIWYG frontend so DOCX, PDF, and WYSIWYG
/// stay 100% consistent: skip empty headings and headings already starting with explicit
/// numbering or ordinal labels (preventing double-numbering like `1 1.1 引言` or `1 公理一：`).
fn should_skip_heading_numbering(text: &str) -> bool {
    let s = text.trim();
    if s.is_empty() {
        return true;
    }
    let first = match s.chars().next() {
        Some(c) => c,
        None => return true,
    };

    // Circled numbers: ①..⑳
    if is_circled_number(first) {
        return true;
    }

    // Decimal / dotted numbering: "1. Intro", "1.1 背景", "1) Step", "1、概述", "01 引言"
    if first.is_ascii_digit() {
        let mut idx = 0;
        let mut dots = 0usize;
        for (b_idx, c) in s.char_indices() {
            if c.is_ascii_digit() {
                idx = b_idx + c.len_utf8();
            } else if c == '.' && s[b_idx + 1..].starts_with(|nc: char| nc.is_ascii_digit()) {
                dots += 1;
                idx = b_idx + 1;
            } else {
                break;
            }
        }
        let rest = &s[idx..];
        if rest.is_empty() {
            return dots > 0;
        }
        if let Some(next_c) = rest.chars().next() {
            if matches!(next_c, '.' | ')' | '、' | ':' | '：') || next_c.is_whitespace() {
                return true;
            }
            if dots > 0 && ('\u{4e00}'..='\u{9fff}').contains(&next_c) {
                return true;
            }
        }
    }

    // Parenthesized numbers: "(1)", "（一）", "(a)"
    if first == '(' || first == '（' {
        let rest = &s[first.len_utf8()..].trim_start();
        if let Some(close_pos) = rest.find([')', '）']) {
            let inner = rest[..close_pos].trim();
            if !inner.is_empty()
                && (inner.chars().all(|c| c.is_ascii_digit())
                    || inner.chars().all(is_cjk_numeral)
                    || (inner.len() == 1 && inner.chars().all(|c| c.is_ascii_alphabetic())))
            {
                return true;
            }
        }
    }

    // Chinese numeral prefix: "一、总则", "二：方法"
    if is_cjk_numeral(first) {
        let rest = s.trim_start_matches(is_cjk_numeral);
        if let Some(next_c) = rest.chars().next() {
            if matches!(next_c, '、' | '.' | '．' | ':' | '：') || next_c.is_whitespace() {
                return true;
            }
        }
    }

    // Chinese ordinal chapter/section: "第一章", "第 2 节"
    if let Some(rest) = s.strip_prefix('第') {
        let rest = rest.trim_start();
        let after_num = if rest.starts_with(|c: char| c.is_ascii_digit()) {
            rest.trim_start_matches(|c: char| c.is_ascii_digit())
        } else {
            rest.trim_start_matches(is_cjk_numeral)
        };
        if after_num.len() < rest.len() {
            let after_num = after_num.trim_start();
            if let Some(unit) = after_num.chars().next() {
                if matches!(unit, '章' | '节' | '篇' | '部' | '条' | '款' | '项' | '讲' | '回' | '步') {
                    return true;
                }
            }
        }
    }

    // Chinese labeled structural headings followed by a number/numeral/letter
    for kw in [
        "附录", "公理", "定理", "引理", "命题", "推论", "定义", "假设", "例题", "例", "步骤", "阶段", "专题", "模块", "任务", "方案",
    ] {
        if let Some(rest) = s.strip_prefix(kw) {
            let rest = rest.trim_start();
            let after_ord = if rest.starts_with(|c: char| c.is_ascii_digit()) {
                rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
            } else if rest.starts_with(is_cjk_numeral) {
                rest.trim_start_matches(is_cjk_numeral)
            } else if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
                &rest[1..]
            } else {
                rest
            };
            if after_ord.len() < rest.len()
                && (after_ord.is_empty() || after_ord.chars().next().is_some_and(is_heading_sep))
            {
                return true;
            }
        }
    }

    // English chapter/section/theorem/step labels: "Chapter 1", "Step 2:", "Appendix A"
    let lower = s.to_ascii_lowercase();
    for kw in [
        "chapter ", "section ", "part ", "appendix ", "step ", "phase ", "stage ", "module ",
        "task ", "axiom ", "theorem ", "lemma ", "proposition ", "corollary ", "definition ",
        "remark ", "example ",
    ] {
        if let Some(rest) = lower.strip_prefix(kw) {
            let rest = rest.trim_start();
            let after_ord = if rest.starts_with(|c: char| c.is_ascii_digit()) {
                rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
            } else if rest.starts_with(['i', 'v', 'x', 'l', 'c', 'd', 'm']) {
                let trimmed = rest.trim_start_matches(['i', 'v', 'x', 'l', 'c', 'd', 'm']);
                if trimmed.is_empty() || trimmed.chars().next().is_some_and(is_heading_sep) {
                    trimmed
                } else {
                    rest
                }
            } else if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
                &rest[1..]
            } else {
                rest
            };
            if after_ord.len() < rest.len()
                && (after_ord.is_empty() || after_ord.chars().next().is_some_and(is_heading_sep))
            {
                return true;
            }
        }
    }

    // Uppercase Roman numeral prefix: "I. Intro", "II. Methods"
    if matches!(first, 'I' | 'V' | 'X') {
        let after_roman = s.trim_start_matches(['I', 'V', 'X']);
        let roman_len = s.len() - after_roman.len();
        if (1..=5).contains(&roman_len) {
            if let Some(next_c) = after_roman.chars().next() {
                if matches!(next_c, '.' | ')' | '、' | ':' | '：') || next_c.is_whitespace() {
                    return true;
                }
            }
        }
    }

    // Uppercase letter outline: "A. Overview", "B) Details"
    if first.is_ascii_uppercase() && s.len() >= 3 {
        let bytes = s.as_bytes();
        if matches!(bytes[1], b'.' | b')') && bytes[2].is_ascii_whitespace() {
            return true;
        }
    }

    false
}

fn detect_min_heading_level(blocks: &[BlockNode]) -> u8 {
    blocks
        .iter()
        .filter_map(|b| match b {
            BlockNode::Heading { level, content, .. } => {
                let plain = inlines_to_plain_text(content);
                if should_skip_heading_numbering(&plain) {
                    None
                } else {
                    Some((*level).clamp(1, 4))
                }
            }
            _ => None,
        })
        .min()
        .unwrap_or(1)
}

/// Emits `word/document.xml` plus dynamic relationships (hyperlinks, footnotes, media).
pub fn emit_document_xml(
    doc: &Document,
    theme: &ThemeSpec,
    base_dir: Option<&Path>,
) -> EmittedDocument {
    let min_heading_level = detect_min_heading_level(&doc.content);
    let mut ctx = EmitCtx::new(theme, base_dir, min_heading_level);
    let mut xml = String::with_capacity(8192);
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>"#,
    );

    if doc.content.is_empty() {
        xml.push_str("<w:p/>");
    } else {
        for block in &doc.content {
            emit_block(block, &mut ctx, &mut xml);
        }
    }

    let has_header = theme.header_footer.show_header && !theme.header_footer.header_text.is_empty();
    let has_footer = theme.header_footer.show_page_numbers;

    // Section properties (A4 page dimensions & margins from ThemeSpec)
    let pg_w = PaperSpec::mm_to_twips(theme.paper.width_mm);
    let pg_h = PaperSpec::mm_to_twips(theme.paper.height_mm);
    let mar_t = PaperSpec::mm_to_twips(theme.paper.margin_top_mm);
    let mar_b = PaperSpec::mm_to_twips(theme.paper.margin_bottom_mm);
    let mar_l = PaperSpec::mm_to_twips(theme.paper.margin_left_mm);
    let mar_r = PaperSpec::mm_to_twips(theme.paper.margin_right_mm);

    xml.push_str("<w:sectPr>");
    if has_header {
        xml.push_str(r#"<w:headerReference w:type="default" r:id="rId5"/>"#);
    }
    if has_footer {
        xml.push_str(r#"<w:footerReference w:type="default" r:id="rId6"/>"#);
    }
    xml.push_str(&format!(
        r#"<w:pgSz w:w="{pg_w}" w:h="{pg_h}"/><w:pgMar w:top="{mar_t}" w:right="{mar_r}" w:bottom="{mar_b}" w:left="{mar_l}" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr>"#
    ));
    xml.push_str("</w:body></w:document>");

    EmittedDocument {
        document_xml: xml,
        hyperlinks: ctx.hyperlinks,
        footnotes: ctx.footnotes,
        media: ctx.media,
        ordered_lists: ctx.ordered_lists,
        has_header,
        has_footer,
    }
}

fn text_align_to_jc(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "left",
        TextAlign::Center => "center",
        TextAlign::Right => "right",
        TextAlign::Justify => "both",
    }
}

fn emit_block(block: &BlockNode, ctx: &mut EmitCtx<'_>, out: &mut String) {
    match block {
        BlockNode::Heading {
            level,
            align,
            content,
        } => {
            let lvl = (*level).clamp(1, 4);
            let plain = inlines_to_plain_text(content);
            let prefix = if ctx.block_depth > 0 || should_skip_heading_numbering(&plain) {
                String::new()
            } else {
                ctx.next_heading_prefix(lvl)
            };
            let jc_xml = align
                .map(|a| format!(r#"<w:jc w:val="{}"/>"#, text_align_to_jc(a)))
                .unwrap_or_default();
            out.push_str(&format!(
                r#"<w:p><w:pPr><w:pStyle w:val="Heading{lvl}"/>{jc_xml}</w:pPr>"#
            ));
            if !prefix.is_empty() {
                let lat = escape_attr(&ctx.theme.fonts.heading_latin);
                let cjk = escape_attr(&ctx.theme.fonts.heading_cjk);
                out.push_str(&format!(
                    r#"<w:r><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}" w:cs="{lat}"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#,
                    escape_text(&prefix)
                ));
            }
            emit_inlines(content, ctx, out, ctx.theme.headings[(lvl - 1) as usize].bold);
            out.push_str("</w:p>");
        }
        BlockNode::Paragraph { align, content } => {
            if let Some(a) = align {
                let zero_ind = if matches!(a, TextAlign::Center | TextAlign::Right) {
                    r#"<w:ind w:firstLine="0" w:firstLineChars="0"/>"#
                } else {
                    ""
                };
                out.push_str(&format!(
                    r#"<w:p><w:pPr>{zero_ind}<w:jc w:val="{}"/></w:pPr>"#,
                    text_align_to_jc(*a)
                ));
            } else {
                out.push_str("<w:p>");
            }
            emit_inlines(content, ctx, out, false);
            out.push_str("</w:p>");
        }
        BlockNode::BulletList { items } => {
            let ilvl = ctx.list_depth.min(3);
            let left = 420 + ilvl * 360;
            ctx.list_depth += 1;
            ctx.block_depth += 1;
            for item in items {
                for b in &item.content {
                    if let BlockNode::Paragraph { content, .. } = b {
                        out.push_str(&format!(
                            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{ilvl}"/><w:numId w:val="1"/></w:numPr><w:ind w:firstLine="0" w:firstLineChars="0" w:left="{left}" w:hanging="240"/></w:pPr>"#,
                        ));
                        emit_inlines(content, ctx, out, false);
                        out.push_str("</w:p>");
                    } else {
                        emit_block(b, ctx, out);
                    }
                }
            }
            ctx.block_depth -= 1;
            ctx.list_depth -= 1;
        }
        BlockNode::OrderedList { start, items } => {
            let ilvl = ctx.list_depth.min(3);
            let left = 420 + ilvl * 360;
            let prev_num_id = ctx.active_ordered_num_id;
            let num_id = if let Some(active) = prev_num_id {
                active
            } else {
                let allocated = ctx.next_ordered_num_id;
                ctx.next_ordered_num_id += 1;
                ctx.ordered_lists.push((allocated, (*start).max(1)));
                ctx.active_ordered_num_id = Some(allocated);
                allocated
            };
            ctx.list_depth += 1;
            ctx.block_depth += 1;
            for item in items {
                for b in &item.content {
                    if let BlockNode::Paragraph { content, .. } = b {
                        out.push_str(&format!(
                            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{ilvl}"/><w:numId w:val="{num_id}"/></w:numPr><w:ind w:firstLine="0" w:firstLineChars="0" w:left="{left}" w:hanging="240"/></w:pPr>"#,
                        ));
                        emit_inlines(content, ctx, out, false);
                        out.push_str("</w:p>");
                    } else {
                        emit_block(b, ctx, out);
                    }
                }
            }
            ctx.block_depth -= 1;
            ctx.list_depth -= 1;
            ctx.active_ordered_num_id = prev_num_id;
        }
        BlockNode::Blockquote { content } => {
            ctx.block_depth += 1;
            for b in content {
                if let BlockNode::Paragraph { content: inlines, .. } = b {
                    out.push_str(
                        r#"<w:p><w:pPr><w:pBdr><w:left w:val="single" w:sz="18" w:space="8" w:color="94A3B8"/></w:pBdr><w:ind w:left="480" w:firstLine="0" w:firstLineChars="0"/></w:pPr>"#,
                    );
                    emit_inlines(inlines, ctx, out, false);
                    out.push_str("</w:p>");
                } else {
                    emit_block(b, ctx, out);
                }
            }
            ctx.block_depth -= 1;
        }
        BlockNode::Callout {
            kind,
            title,
            content,
        } => {
            let (label, accent, bg) = match kind {
                CalloutKind::Note => ("说明", "2563EB", "EFF6FF"),
                CalloutKind::Tip => ("提示", "059669", "ECFDF5"),
                CalloutKind::Warning => ("注意", "D97706", "FFFBEB"),
                CalloutKind::Important => ("重要", "7C3AED", "F5F3FF"),
            };
            let heading = title.as_deref().unwrap_or(label);
            let callout_body_ppr = format!(
                r#"<w:pPr><w:pBdr><w:left w:val="single" w:sz="24" w:space="8" w:color="{accent}"/></w:pBdr><w:shd w:val="clear" w:color="auto" w:fill="{bg}"/><w:ind w:left="240" w:right="240" w:firstLine="0" w:firstLineChars="0"/></w:pPr>"#,
            );
            let callout_title_ppr = format!(
                r#"<w:pPr><w:keepNext/><w:pBdr><w:left w:val="single" w:sz="24" w:space="8" w:color="{accent}"/></w:pBdr><w:shd w:val="clear" w:color="auto" w:fill="{bg}"/><w:ind w:left="240" w:right="240" w:firstLine="0" w:firstLineChars="0"/></w:pPr>"#,
            );
            out.push_str(&format!(
                r#"<w:p>{callout_title_ppr}<w:r><w:rPr><w:b/><w:bCs/><w:color w:val="{accent}"/></w:rPr><w:t>{heading}</w:t></w:r></w:p>"#,
                heading = escape_text(heading),
            ));
            ctx.block_depth += 1;
            for b in content {
                if let BlockNode::Paragraph { content: inlines, .. } = b {
                    out.push_str(&format!("<w:p>{callout_body_ppr}"));
                    emit_inlines(inlines, ctx, out, false);
                    out.push_str("</w:p>");
                } else {
                    emit_block(b, ctx, out);
                }
            }
            ctx.block_depth -= 1;
        }
        BlockNode::CodeBlock { code, .. } => {
            let lines: Vec<&str> = code.lines().collect();
            if lines.is_empty() {
                out.push_str(r#"<w:p><w:pPr><w:pStyle w:val="CodeBlock"/></w:pPr></w:p>"#);
            } else {
                let keep_together = lines.len() <= 15;
                for (idx, line) in lines.iter().enumerate() {
                    let keep_next = if keep_together && idx + 1 < lines.len() {
                        "<w:keepNext/>"
                    } else {
                        ""
                    };
                    out.push_str(&format!(
                        r#"<w:p><w:pPr><w:pStyle w:val="CodeBlock"/>{keep_next}<w:keepLines/></w:pPr><w:r><w:t xml:space="preserve">"#,
                    ));
                    out.push_str(&escape_text(line));
                    out.push_str("</w:t></w:r></w:p>");
                }
            }
        }
        BlockNode::MathBlock { latex } => {
            let opts = OmmlOptions {
                math_font: ctx.theme.fonts.math_font.clone(),
                cjk_font: ctx.theme.fonts.body_cjk.clone(),
                display_mode: true,
            };
            out.push_str(r#"<w:p><w:pPr><w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="center"/></w:pPr>"#);
            match compile_latex(latex, &opts) {
                OmmlResult::Native(omml) => out.push_str(&omml),
                OmmlResult::Fallback { latex: raw, .. } => {
                    out.push_str(&format!(
                        r#"<w:r><w:rPr><w:rFonts w:ascii="{m}" w:hAnsi="{m}" w:eastAsia="{c}"/></w:rPr><w:t xml:space="preserve">{raw}</w:t></w:r>"#,
                        m = escape_attr(&ctx.theme.fonts.mono_latin),
                        c = escape_attr(&ctx.theme.fonts.mono_cjk),
                        raw = escape_text(&raw),
                    ));
                }
            }
            out.push_str("</w:p>");
        }
        BlockNode::Table { caption, rows } => {
            if let Some(cap) = caption {
                emit_seq_caption(cap, "Table", TextAlign::Center, out);
            }
            emit_table(rows, ctx, out);
        }
        BlockNode::Figure {
            src,
            alt,
            caption,
            diagram_kind,
            diagram_source,
            width_pct,
            align,
        } => {
            let jc = match align.unwrap_or(TextAlign::Center) {
                TextAlign::Left => "left",
                TextAlign::Right => "right",
                TextAlign::Center | TextAlign::Justify => "center",
            };
            let keep_next = if caption.is_some() { "<w:keepNext/>" } else { "" };
            let mut embedded_drawing: Option<String> = None;
            if let Some(src_str) = src {
                let img_idx = ctx.media.len() + 1;
                let loaded = if src_str.starts_with("data:image/") {
                    let rel_id = ctx.alloc_rel_id();
                    load_image_from_data_uri(
                        src_str,
                        rel_id,
                        img_idx,
                        ctx.theme.content_width_mm(),
                        *width_pct,
                    )
                } else {
                    let candidate = if Path::new(src_str).is_absolute() {
                        std::path::PathBuf::from(src_str)
                    } else if let Some(base) = ctx.base_dir {
                        base.join(src_str)
                    } else {
                        std::path::PathBuf::from(src_str)
                    };
                    if candidate.exists() {
                        let rel_id = ctx.alloc_rel_id();
                        load_local_image(
                            &candidate,
                            rel_id,
                            img_idx,
                            ctx.theme.content_width_mm(),
                            *width_pct,
                        )
                    } else {
                        None
                    }
                };

                if let Some(media) = loaded {
                    let drawing =
                        emit_inline_drawing(&media, img_idx, alt.as_deref().unwrap_or("Figure"));
                    ctx.media.push(media);
                    embedded_drawing = Some(drawing);
                }
            }

            if let Some(drawing) = embedded_drawing {
                out.push_str(&format!(
                    r#"<w:p><w:pPr>{keep_next}<w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="{jc}"/></w:pPr>"#
                ));
                out.push_str(&drawing);
                out.push_str("</w:p>");
            } else {
                let desc = match diagram_kind {
                    Some(DiagramKind::Mermaid) => format!(
                        "[Mermaid 图形占位 — 源码保留 {} 字符]",
                        diagram_source.as_deref().map(str::len).unwrap_or(0)
                    ),
                    Some(DiagramKind::Svg) => format!(
                        "[SVG 图形占位 — 源码保留 {} 字符]",
                        diagram_source.as_deref().map(str::len).unwrap_or(0)
                    ),
                    None => format!(
                        "[图片: {}]",
                        alt.as_deref().or(src.as_deref()).unwrap_or("未命名图片")
                    ),
                };
                out.push_str(&format!(
                    r#"<w:p><w:pPr>{keep_next}<w:shd w:val="clear" w:color="auto" w:fill="F8FAFC"/><w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="{jc}"/></w:pPr><w:r><w:rPr><w:color w:val="475569"/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
                    escape_text(&desc)
                ));
            }
            if let Some(cap) = caption {
                emit_seq_caption(cap, "Figure", align.unwrap_or(TextAlign::Center), out);
            }
        }
        BlockNode::PageBreak => {
            out.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
        }
    }
}

fn emit_seq_caption(caption: &str, seq_name: &str, align: TextAlign, out: &mut String) {
    let trimmed = caption.trim();
    let default_prefix = if seq_name == "Table" { "表 " } else { "图 " };
    let (prefix, body) = split_caption_prefix(trimmed, default_prefix);
    let jc = text_align_to_jc(align);
    let keep_next = if seq_name == "Table" { "<w:keepNext/>" } else { "" };

    out.push_str(&format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Caption"/>{keep_next}<w:jc w:val="{jc}"/></w:pPr>"#
    ));
    out.push_str(&format!(
        r#"<w:r><w:t xml:space="preserve">{}</w:t></w:r>"#,
        escape_text(prefix)
    ));
    out.push_str(&format!(
        r#"<w:fldSimple w:instr=" SEQ {seq_name} \* ARABIC "><w:r><w:t>1</w:t></w:r></w:fldSimple>"#
    ));
    if !body.is_empty() {
        let sep = if body.starts_with('：') || body.starts_with(':') || body.starts_with(' ') {
            ""
        } else {
            "："
        };
        out.push_str(&format!(
            r#"<w:r><w:t xml:space="preserve">{sep}{}</w:t></w:r>"#,
            escape_text(body)
        ));
    }
    out.push_str("</w:p>");
}

fn split_caption_prefix<'a>(caption: &'a str, default_prefix: &'static str) -> (&'static str, &'a str) {
    for (kw, out_prefix) in [
        ("表", "表 "),
        ("图", "图 "),
        ("Table", "Table "),
        ("Figure", "Figure "),
        ("Fig.", "Fig. "),
    ] {
        if let Some(rest) = caption.strip_prefix(kw) {
            let rest = rest.trim_start();
            let after_num = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
            let body = after_num.trim_start_matches(['：', ':', ' ']);
            return (out_prefix, body);
        }
    }
    (default_prefix, caption)
}

#[derive(Clone, Copy)]
struct ActiveSpan {
    remaining_rows: u32,
    colspan: u32,
}

fn emit_table(rows: &[TableRow], ctx: &mut EmitCtx<'_>, out: &mut String) {
    if rows.is_empty() {
        return;
    }

    let theme = ctx.theme;
    let total_width_twips = PaperSpec::mm_to_twips(theme.content_width_mm());
    let num_cols = compute_max_grid_cols(rows);
    let col_widths = compute_column_widths(rows, num_cols, total_width_twips);
    let outer_sz = pt_to_eighths(theme.table.outer_border_pt);
    let inner_sz = pt_to_eighths(theme.table.inner_border_pt);
    let bdr_col = escape_attr(&theme.table.border_color_hex);
    let tbl_font_sz = pt_to_half_pt(theme.table.font_size_pt);

    out.push_str("<w:tbl><w:tblPr>");
    out.push_str(&format!(
        r#"<w:tblW w:w="{total_width_twips}" w:type="dxa"/><w:jc w:val="center"/>"#
    ));

    if theme.table.three_line_table {
        out.push_str(&format!(
            r#"<w:tblBorders><w:top w:val="single" w:sz="{outer_sz}" w:space="0" w:color="{bdr_col}"/><w:bottom w:val="single" w:sz="{outer_sz}" w:space="0" w:color="{bdr_col}"/><w:left w:val="none"/><w:right w:val="none"/><w:insideH w:val="none"/><w:insideV w:val="none"/></w:tblBorders>"#
        ));
    } else {
        out.push_str(&format!(
            r#"<w:tblBorders><w:top w:val="single" w:sz="{outer_sz}" w:space="0" w:color="{bdr_col}"/><w:bottom w:val="single" w:sz="{outer_sz}" w:space="0" w:color="{bdr_col}"/><w:left w:val="single" w:sz="{outer_sz}" w:space="0" w:color="{bdr_col}"/><w:right w:val="single" w:sz="{outer_sz}" w:space="0" w:color="{bdr_col}"/><w:insideH w:val="single" w:sz="{inner_sz}" w:space="0" w:color="{bdr_col}"/><w:insideV w:val="single" w:sz="{inner_sz}" w:space="0" w:color="{bdr_col}"/></w:tblBorders>"#
        ));
    }
    out.push_str(
        r#"<w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="80" w:type="dxa"/><w:bottom w:w="80" w:type="dxa"/><w:left w:w="120" w:type="dxa"/><w:right w:w="120" w:type="dxa"/></w:tblCellMar></w:tblPr>"#,
    );

    out.push_str("<w:tblGrid>");
    for w in &col_widths {
        out.push_str(&format!(r#"<w:gridCol w:w="{w}"/>"#));
    }
    out.push_str("</w:tblGrid>");

    // 2D occupancy tracker for emitting valid OOXML <w:vMerge/> continuation cells
    let mut active_vmerges: Vec<Option<ActiveSpan>> = vec![None; num_cols];

    for row in rows {
        out.push_str("<w:tr><w:trPr>");
        if row.is_header && theme.table.repeat_header {
            out.push_str("<w:tblHeader/>");
        }
        if theme.table.prevent_row_split {
            out.push_str("<w:cantSplit/>");
        }
        out.push_str("</w:trPr>");

        let mut col_cursor = 0usize;
        let mut cell_iter = row.cells.iter();

        while col_cursor < num_cols {
            // If this grid column is occupied by a rowspan from a previous row, emit <w:vMerge/> continuation cell
            if let Some(span_info) = active_vmerges[col_cursor] {
                let span = span_info.colspan as usize;
                let cell_w = sum_col_widths(&col_widths, col_cursor, span);
                out.push_str("<w:tc><w:tcPr>");
                out.push_str(&format!(r#"<w:tcW w:w="{cell_w}" w:type="dxa"/>"#));
                if span_info.colspan > 1 {
                    out.push_str(&format!(r#"<w:gridSpan w:val="{}"/>"#, span_info.colspan));
                }
                out.push_str("<w:vMerge/>");
                if row.is_header && theme.table.three_line_table {
                    out.push_str(&format!(
                        r#"<w:tcBorders><w:bottom w:val="single" w:sz="{inner_sz}" w:space="0" w:color="{bdr_col}"/></w:tcBorders>"#
                    ));
                }
                out.push_str("</w:tcPr><w:p/></w:tc>");

                // Decrement remaining_rows for this occupied slot
                let next_rem = span_info.remaining_rows.saturating_sub(1);
                for slot in &mut active_vmerges[col_cursor..(col_cursor + span).min(num_cols)] {
                    if next_rem == 0 {
                        *slot = None;
                    } else {
                        *slot = Some(ActiveSpan {
                            remaining_rows: next_rem,
                            colspan: span_info.colspan,
                        });
                    }
                }
                col_cursor += span;
                continue;
            }

            let Some(cell) = cell_iter.next() else {
                // Pad trailing empty cell if row was short
                let cell_w = sum_col_widths(&col_widths, col_cursor, 1);
                out.push_str(&format!(
                    r#"<w:tc><w:tcPr><w:tcW w:w="{cell_w}" w:type="dxa"/></w:tcPr><w:p/></w:tc>"#
                ));
                col_cursor += 1;
                continue;
            };

            let span = (cell.colspan as usize).max(1);
            let cell_w = sum_col_widths(&col_widths, col_cursor, span);

            out.push_str("<w:tc><w:tcPr>");
            out.push_str(&format!(r#"<w:tcW w:w="{cell_w}" w:type="dxa"/>"#));
            if cell.colspan > 1 {
                out.push_str(&format!(r#"<w:gridSpan w:val="{}"/>"#, cell.colspan));
            }
            if cell.rowspan > 1 {
                out.push_str(r#"<w:vMerge w:val="restart"/>"#);
                for slot in &mut active_vmerges[col_cursor..(col_cursor + span).min(num_cols)] {
                    *slot = Some(ActiveSpan {
                        remaining_rows: cell.rowspan - 1,
                        colspan: cell.colspan,
                    });
                }
            }
            if row.is_header && theme.table.three_line_table {
                out.push_str(&format!(
                    r#"<w:tcBorders><w:bottom w:val="single" w:sz="{inner_sz}" w:space="0" w:color="{bdr_col}"/></w:tcBorders>"#
                ));
            }
            if row.is_header {
                if let Some(fill) = &theme.table.header_fill_hex {
                    out.push_str(&format!(
                        r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
                        escape_attr(fill)
                    ));
                }
            }
            out.push_str(r#"<w:vAlign w:val="center"/></w:tcPr>"#);

            let jc = text_align_to_jc(cell.align);
            let keep_next = if row.is_header && rows.len() > 1 {
                "<w:keepNext/>"
            } else {
                ""
            };
            out.push_str(&format!(
                r#"<w:p><w:pPr>{keep_next}<w:spacing w:before="0" w:after="0"/><w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="{jc}"/></w:pPr>"#
            ));
            emit_inlines_with_size(&cell.content, ctx, out, row.is_header, Some(tbl_font_sz));
            out.push_str("</w:p></w:tc>");

            col_cursor += span;
        }
        out.push_str("</w:tr>");
    }

    out.push_str("</w:tbl>");
}

fn sum_col_widths(widths: &[u32], start: usize, span: usize) -> u32 {
    (start..(start + span).min(widths.len()))
        .map(|idx| widths[idx])
        .sum::<u32>()
        .max(600)
}

fn compute_max_grid_cols(rows: &[TableRow]) -> usize {
    let mut active: Vec<u32> = Vec::new();
    let mut max_cols = 1usize;

    for row in rows {
        let mut col = 0usize;
        for cell in &row.cells {
            while col < active.len() && active[col] > 0 {
                col += 1;
            }
            let span = (cell.colspan as usize).max(1);
            if active.len() < col + span {
                active.resize(col + span, 0);
            }
            if cell.rowspan > 1 {
                for slot in &mut active[col..col + span] {
                    *slot = cell.rowspan;
                }
            }
            col += span;
        }
        while col < active.len() && active[col] > 0 {
            col += 1;
        }
        max_cols = max_cols.max(col);
        for slot in &mut active {
            *slot = slot.saturating_sub(1);
        }
    }
    max_cols
}

fn compute_column_widths(rows: &[TableRow], num_cols: usize, total_twips: u32) -> Vec<u32> {
    if num_cols == 0 {
        return Vec::new();
    }
    let mut raw_lens = vec![4.0_f64; num_cols];
    for row in rows {
        let mut col = 0;
        for cell in &row.cells {
            if cell.colspan == 1 && col < num_cols {
                // CJK characters are ~1.8x wider than ASCII in Word tables
                let visual_len: f64 = inlines_to_plain_text(&cell.content)
                    .chars()
                    .map(|c| if c as u32 >= 0x2E80 { 1.8 } else { 1.0 })
                    .sum();
                raw_lens[col] = raw_lens[col].max(visual_len.clamp(4.0, 56.0));
            }
            col += cell.colspan as usize;
        }
    }

    // Sub-linear damping prevents long description columns from crushing short ID/label columns
    let weights: Vec<f64> = raw_lens.into_iter().map(|v| v.powf(0.65)).collect();
    let sum: f64 = weights.iter().sum();
    let min_col: u32 = if num_cols <= 5 {
        1150.min(total_twips / num_cols as u32)
    } else {
        (total_twips / (num_cols as u32 * 2)).max(650)
    };

    let mut widths: Vec<u32> = weights
        .into_iter()
        .map(|w| ((w / sum) * total_twips as f64).round().max(min_col as f64) as u32)
        .collect();

    // Re-normalize so total width matches `total_twips` without violating `min_col`
    let current_sum: u32 = widths.iter().sum();
    if current_sum > total_twips {
        let mut excess = current_sum - total_twips;
        let slack_total: u32 = widths.iter().map(|&w| w.saturating_sub(min_col)).sum();
        if slack_total > 0 {
            for w in &mut widths {
                let slack = w.saturating_sub(min_col);
                if slack > 0 && excess > 0 {
                    let cut = (((slack as u64 * excess as u64) / slack_total as u64) as u32)
                        .min(slack)
                        .min(excess);
                    *w -= cut;
                    excess -= cut;
                }
            }
            // Trim any leftover rounding remainder from the widest column
            if excess > 0 {
                if let Some(max_w) = widths.iter_mut().max() {
                    let cut = max_w.saturating_sub(min_col).min(excess);
                    *max_w -= cut;
                }
            }
        }
    } else if current_sum < total_twips {
        if let Some(max_w) = widths.iter_mut().max() {
            *max_w += total_twips - current_sum;
        }
    }
    widths
}

fn emit_inlines(inlines: &[InlineNode], ctx: &mut EmitCtx<'_>, out: &mut String, force_bold: bool) {
    emit_inlines_with_size(inlines, ctx, out, force_bold, None);
}

fn emit_inlines_with_size(
    inlines: &[InlineNode],
    ctx: &mut EmitCtx<'_>,
    out: &mut String,
    force_bold: bool,
    override_half_pt: Option<u32>,
) {
    for node in inlines {
        match node {
            InlineNode::Text { text, marks } => {
                let link_href = marks.iter().find_map(|m| match m {
                    Mark::Link { href, .. } => {
                        let trimmed = href.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed)
                        }
                    }
                    _ => None,
                });

                if let Some(href) = link_href {
                    let rel_id = ctx.alloc_rel_id();
                    ctx.hyperlinks.push((rel_id.clone(), href.to_string()));
                    out.push_str(&format!(
                        r#"<w:hyperlink r:id="{}" w:history="1">"#,
                        escape_attr(&rel_id)
                    ));
                }

                let is_bold = force_bold || marks.contains(&Mark::Bold);
                let is_italic = marks.contains(&Mark::Italic);
                let is_underline = marks.contains(&Mark::Underline) || link_href.is_some();
                let is_strike = marks.contains(&Mark::Strike);
                let is_code = marks.contains(&Mark::Code);
                let is_sup = marks.contains(&Mark::Superscript);
                let is_sub = marks.contains(&Mark::Subscript);

                let mark_font_family = marks.iter().find_map(|m| match m {
                    Mark::FontFamily { family } => Some(family.as_str()),
                    _ => None,
                });
                let mark_half_pt = marks.iter().find_map(|m| match m {
                    Mark::FontSize { size } => parse_pt_to_half_pt(size),
                    _ => None,
                });
                let explicit_color = marks.iter().rev().find_map(|m| match m {
                    Mark::TextColor { color } => normalize_ooxml_hex_color(color),
                    _ => None,
                });
                let resolved_color = explicit_color.or_else(|| {
                    if link_href.is_some() {
                        Some("1D4ED8".to_string())
                    } else {
                        None
                    }
                });
                let resolved_shd = if is_code && ctx.theme.code.inline_code_box {
                    normalize_ooxml_hex_color(&ctx.theme.code.background_hex)
                } else {
                    marks.iter().rev().find_map(|m| match m {
                        Mark::Highlight { color } => normalize_ooxml_hex_color(color),
                        _ => None,
                    })
                };

                let (default_lat, default_cjk) = if is_code {
                    (
                        ctx.theme.fonts.mono_latin.as_str(),
                        ctx.theme.fonts.mono_cjk.as_str(),
                    )
                } else {
                    (
                        ctx.theme.fonts.body_latin.as_str(),
                        ctx.theme.fonts.body_cjk.as_str(),
                    )
                };
                let (lat, cjk) = if let Some(fam) = mark_font_family {
                    extract_docx_font_pair(fam, default_lat, default_cjk)
                } else {
                    (default_lat.to_string(), default_cjk.to_string())
                };

                // Strict ECMA-376 CT_RPr child sequence:
                // rFonts -> b/bCs -> i/iCs -> strike -> color -> sz/szCs -> u -> shd -> vertAlign
                out.push_str("<w:r><w:rPr>");
                out.push_str(&format!(
                    r#"<w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}" w:cs="{lat}"/>"#,
                    lat = escape_attr(&lat),
                    cjk = escape_attr(&cjk),
                ));
                if is_bold {
                    out.push_str("<w:b/><w:bCs/>");
                }
                if is_italic {
                    out.push_str("<w:i/><w:iCs/>");
                }
                if is_strike {
                    out.push_str("<w:strike/>");
                }
                if let Some(col) = resolved_color {
                    out.push_str(&format!(r#"<w:color w:val="{col}"/>"#));
                }
                if let Some(sz) = mark_half_pt.or(override_half_pt) {
                    out.push_str(&format!(r#"<w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/>"#));
                }
                if is_underline {
                    out.push_str(r#"<w:u w:val="single"/>"#);
                }
                if let Some(fill) = resolved_shd {
                    out.push_str(&format!(
                        r#"<w:shd w:val="clear" w:color="auto" w:fill="{fill}"/>"#,
                    ));
                }
                if is_sup {
                    out.push_str(r#"<w:vertAlign w:val="superscript"/>"#);
                } else if is_sub {
                    out.push_str(r#"<w:vertAlign w:val="subscript"/>"#);
                }
                out.push_str(r#"</w:rPr><w:t xml:space="preserve">"#);
                out.push_str(&escape_text(text));
                out.push_str("</w:t></w:r>");

                if link_href.is_some() {
                    out.push_str("</w:hyperlink>");
                }
            }
            InlineNode::MathInline { latex } => {
                let opts = OmmlOptions {
                    math_font: ctx.theme.fonts.math_font.clone(),
                    cjk_font: ctx.theme.fonts.body_cjk.clone(),
                    display_mode: false,
                };
                match compile_latex(latex, &opts) {
                    OmmlResult::Native(omml) => out.push_str(&omml),
                    OmmlResult::Fallback { latex: raw, .. } => {
                        out.push_str(&format!(
                            r#"<w:r><w:t xml:space="preserve">{}</w:t></w:r>"#,
                            escape_text(&raw)
                        ));
                    }
                }
            }
            InlineNode::Footnote { id, content } => {
                let fn_id = (ctx.footnotes.len() as u32) + 1;
                let text = if content.is_empty() {
                    format!("[脚注 {id}]")
                } else {
                    content.clone()
                };
                ctx.footnotes.push((fn_id, text));
                out.push_str(&format!(
                    r#"<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="{fn_id}"/></w:r>"#
                ));
            }
            InlineNode::HardBreak => {
                out.push_str("<w:r><w:br/></w:r>");
            }
        }
    }
}

fn extract_docx_font_pair(css_family: &str, default_lat: &str, default_cjk: &str) -> (String, String) {
    let lower = css_family.to_ascii_lowercase();
    if lower.contains("simsun") || lower.contains("songti") {
        return ("Times New Roman".to_string(), "SimSun".to_string());
    }
    if lower.contains("fangsong") {
        return ("Times New Roman".to_string(), "FangSong".to_string());
    }
    if lower.contains("simhei") || lower.contains("heiti") {
        return ("Times New Roman".to_string(), "SimHei".to_string());
    }
    if lower.contains("kaiti") {
        return ("Times New Roman".to_string(), "KaiTi".to_string());
    }
    if lower.contains("microsoft yahei") || lower.contains("pingfang") {
        return ("Microsoft YaHei".to_string(), "Microsoft YaHei".to_string());
    }
    if lower.contains("times new roman") {
        return ("Times New Roman".to_string(), default_cjk.to_string());
    }
    let first = css_family
        .split(',')
        .next()
        .map(|s| s.trim().trim_matches(['"', '\'']))
        .filter(|s| !s.is_empty())
        .unwrap_or(default_lat);
    (first.to_string(), first.to_string())
}

/// Validates and normalizes CSS hex (`#RGB`, `#RRGGBB`, `RRGGBB`) or `rgb(r, g, b)` colors
/// into strict 6-digit uppercase OOXML `ST_HexColor` values so Word never flags corrupt XML.
fn normalize_ooxml_hex_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix("rgb(")
        .or_else(|| trimmed.strip_prefix("RGB("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let nums: Vec<u8> = inner
            .split(',')
            .filter_map(|p| p.trim().parse::<u8>().ok())
            .collect();
        if nums.len() == 3 {
            return Some(format!("{:02X}{:02X}{:02X}", nums[0], nums[1], nums[2]));
        }
        return None;
    }
    let hex = trimmed.trim_start_matches('#');
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(hex.to_ascii_uppercase());
    }
    if hex.len() == 3 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let bytes = hex.as_bytes();
        let mut out = String::with_capacity(6);
        for &b in bytes {
            let ch = (b as char).to_ascii_uppercase();
            out.push(ch);
            out.push(ch);
        }
        return Some(out);
    }
    None
}

fn parse_pt_to_half_pt(size: &str) -> Option<u32> {
    let trimmed = size.trim();
    let num_str = trimmed
        .strip_suffix("pt")
        .or_else(|| trimmed.strip_suffix("PT"))
        .unwrap_or(trimmed)
        .trim();
    let pt: f64 = num_str.parse().ok()?;
    if !(5.0..=144.0).contains(&pt) {
        return None;
    }
    Some(pt_to_half_pt(pt))
}

fn to_chinese_numeral(n: u32) -> String {
    const DIGITS: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    match n {
        0..=9 => DIGITS[n as usize].to_string(),
        10 => "十".to_string(),
        11..=19 => format!("十{}", DIGITS[(n - 10) as usize]),
        20..=99 => {
            let tens = (n / 10) as usize;
            let ones = (n % 10) as usize;
            if ones == 0 {
                format!("{}十", DIGITS[tens])
            } else {
                format!("{}十{}", DIGITS[tens], DIGITS[ones])
            }
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lmdoc_theme::presets::academic_preset;

    #[test]
    fn inline_font_family_and_size_apply_only_to_marked_run() {
        let doc = Document::new(vec![BlockNode::Paragraph {
            align: None,
            content: vec![
                InlineNode::plain("普通正文"),
                InlineNode::marked(
                    "局部黑体四号",
                    vec![
                        Mark::FontFamily {
                            family: r#""Times New Roman", "Heiti SC", "SimHei", sans-serif"#
                                .to_string(),
                        },
                        Mark::FontSize {
                            size: "14pt".to_string(),
                        },
                    ],
                ),
            ],
        }]);
        let theme = academic_preset();
        let emitted = emit_document_xml(&doc, &theme, None);
        assert!(emitted.document_xml.contains(r#"w:eastAsia="SimHei""#));
        assert!(emitted.document_xml.contains(r#"<w:sz w:val="28"/><w:szCs w:val="28"/>"#));
        // Unmarked sibling run keeps theme default SimSun and no explicit <w:sz> override
        assert!(emitted.document_xml.contains(r#"w:eastAsia="SimSun""#));
    }

    #[test]
    fn adversarial_ooxml_empty_doc_control_chars_color_normalization_and_rpr_order() {
        let theme = academic_preset();

        // 1. Empty document must emit <w:p/> so <w:body> is valid OOXML
        let empty = emit_document_xml(&Document::new(vec![]), &theme, None);
        assert!(empty.document_xml.contains("<w:body><w:p/>"));

        // 2. Control chars stripped, CSS colors normalized, single <w:color>, strict <w:rPr> order
        let doc = Document::new(vec![BlockNode::Paragraph {
            align: None,
            content: vec![
                InlineNode::marked(
                    "含控制符\u{0000}\u{000B}的链接文本",
                    vec![
                        Mark::Bold,
                        Mark::Strike,
                        Mark::Underline,
                        Mark::Superscript,
                        Mark::FontSize {
                            size: "12pt".to_string(),
                        },
                        Mark::TextColor {
                            color: "rgb(255, 0, 16)".to_string(),
                        },
                        Mark::Highlight {
                            color: "#f0a".to_string(),
                        },
                        Mark::Link {
                            href: "https://example.com".to_string(),
                            title: None,
                        },
                    ],
                ),
                InlineNode::marked(
                    "非法颜色被丢弃",
                    vec![Mark::TextColor {
                        color: "not-a-color".to_string(),
                    }],
                ),
            ],
        }]);
        let emitted = emit_document_xml(&doc, &theme, None);
        let xml = &emitted.document_xml;
        assert!(!xml.contains('\u{0000}'));
        assert!(!xml.contains('\u{000B}'));
        assert!(xml.contains(r#"<w:color w:val="FF0010"/>"#));
        assert!(!xml.contains("1D4ED8")); // Explicit color overrides default link blue without duplicate <w:color>
        assert!(xml.contains(r#"w:fill="FF00AA""#));
        assert!(!xml.contains("not-a-color"));

        // Verify strict ECMA-376 <w:rPr> ordering: strike -> color -> sz -> u -> shd -> vertAlign
        let p_strike = xml.find("<w:strike/>").unwrap();
        let p_color = xml.find(r#"<w:color w:val="FF0010"/>"#).unwrap();
        let p_sz = xml.find(r#"<w:sz w:val="24"/>"#).unwrap();
        let p_u = xml.find(r#"<w:u w:val="single"/>"#).unwrap();
        let p_shd = xml.find(r#"w:fill="FF00AA""#).unwrap();
        let p_vert = xml.find(r#"<w:vertAlign w:val="superscript"/>"#).unwrap();
        assert!(p_strike < p_color && p_color < p_sz && p_sz < p_u && p_u < p_shd && p_shd < p_vert);
    }

    #[test]
    fn heading_numbering_skips_empty_nested_and_explicitly_prefixed_headings() {
        let theme = academic_preset();
        let doc = Document::new(vec![
            BlockNode::Heading {
                level: 2,
                align: None,
                content: vec![InlineNode::plain("   ")],
            },
            BlockNode::Heading {
                level: 2,
                align: None,
                content: vec![InlineNode::plain("定义与背景")],
            },
            BlockNode::Blockquote {
                content: vec![BlockNode::Heading {
                    level: 2,
                    align: None,
                    content: vec![InlineNode::plain("引用内小标题")],
                }],
            },
            BlockNode::Heading {
                level: 2,
                align: None,
                content: vec![InlineNode::plain("公理一：能量守恒")],
            },
            BlockNode::Heading {
                level: 2,
                align: None,
                content: vec![InlineNode::plain("1.1 已有编号标题")],
            },
            BlockNode::Heading {
                level: 2,
                align: None,
                content: vec![InlineNode::plain("问题分析")],
            },
        ]);

        let emitted = emit_document_xml(&doc, &theme, None);
        let xml = &emitted.document_xml;

        // First eligible H2 shifts to "1 " (never "0.1 ")
        assert!(xml.contains(r#"<w:t xml:space="preserve">1 </w:t>"#));
        assert!(!xml.contains(r#"<w:t xml:space="preserve">0.1 </w:t>"#));
        // Second eligible H2 ("问题分析") gets "2 " because empty/quoted/labeled headings did not increment
        assert!(xml.contains(r#"<w:t xml:space="preserve">2 </w:t>"#));
        assert!(!xml.contains(r#"<w:t xml:space="preserve">3 </w:t>"#));
        // Explicit prefix headings remain intact without double prefix
        assert!(xml.contains("公理一：能量守恒"));
        assert!(xml.contains("1.1 已有编号标题"));
    }

    #[test]
    fn independent_ordered_lists_paragraph_align_and_figure_keep_next() {
        use lmdoc_ast::ListItem;
        let theme = academic_preset();
        let doc = Document::new(vec![
            BlockNode::Paragraph {
                align: Some(TextAlign::Center),
                content: vec![InlineNode::plain("居中落款")],
            },
            BlockNode::OrderedList {
                start: 1,
                items: vec![ListItem::from_inlines(vec![InlineNode::plain("列表一第一项")])],
            },
            BlockNode::OrderedList {
                start: 5,
                items: vec![ListItem::from_inlines(vec![InlineNode::plain("列表二从五开始")])],
            },
            BlockNode::Figure {
                src: None,
                alt: Some("示意图".to_string()),
                caption: Some("图 1：测试图注".to_string()),
                diagram_kind: None,
                diagram_source: None,
                width_pct: None,
                align: Some(TextAlign::Center),
            },
        ]);

        let emitted = emit_document_xml(&doc, &theme, None);
        assert_eq!(emitted.ordered_lists, vec![(10, 1), (11, 5)]);
        assert!(emitted.document_xml.contains(r#"<w:numId w:val="10"/>"#));
        assert!(emitted.document_xml.contains(r#"<w:numId w:val="11"/>"#));
        assert!(emitted.document_xml.contains(r#"<w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="center"/>"#));
        assert!(emitted.document_xml.contains("<w:keepNext/>"));
    }
}
