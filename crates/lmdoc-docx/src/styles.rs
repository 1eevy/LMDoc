use lmdoc_theme::ThemeSpec;

/// Emits `word/styles.xml` derived from `ThemeSpec`, enforcing dual Latin (`w:ascii`, `w:hAnsi`)
/// and East Asian (`w:eastAsia`) font bindings across Normal, Heading1..4, Caption, and Code styles.
pub fn emit_styles_xml(theme: &ThemeSpec) -> String {
    let body_sz_half_pt = pt_to_half_pt(theme.body.font_size_pt);
    let body_line_240 = (theme.body.line_height_multiple * 240.0).round() as u32;
    let body_after_twips = pt_to_twips(theme.body.space_after_pt);
    let indent_chars_100 = (theme.body.first_line_indent_chars * 100.0).round() as u32;
    let code_sz_half_pt = pt_to_half_pt(theme.code.font_size_pt);
    let caption_sz_half_pt = pt_to_half_pt((theme.body.font_size_pt - 1.0).max(9.0));

    let mut xml = String::with_capacity(4096);
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );

    // DocDefaults
    xml.push_str(&format!(
        r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}" w:cs="{lat}"/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/><w:color w:val="{col}"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="{after}" w:line="{line}" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
        lat = escape_attr(&theme.fonts.body_latin),
        cjk = escape_attr(&theme.fonts.body_cjk),
        sz = body_sz_half_pt,
        col = escape_attr(&theme.body.text_color_hex),
        after = body_after_twips,
        line = body_line_240,
    ));

    // Normal style
    let jc = if theme.body.justify { "both" } else { "left" };
    let ind_xml = if indent_chars_100 > 0 {
        format!(r#"<w:ind w:firstLineChars="{indent_chars_100}"/>"#)
    } else {
        String::new()
    };
    xml.push_str(&format!(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/><w:pPr>{ind_xml}<w:jc w:val="{jc}"/></w:pPr><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}" w:cs="{lat}"/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/></w:rPr></w:style>"#,
        lat = escape_attr(&theme.fonts.body_latin),
        cjk = escape_attr(&theme.fonts.body_cjk),
        sz = body_sz_half_pt,
    ));

    // Heading 1..=4 styles with outlineLvl for automatic Word TOC / navigation pane
    for h in &theme.headings {
        let sz = pt_to_half_pt(h.font_size_pt);
        let before = pt_to_twips(h.space_before_pt);
        let after = pt_to_twips(h.space_after_pt);
        let bold_xml = if h.bold { "<w:b/><w:bCs/>" } else { "" };
        let outline_lvl = h.level.saturating_sub(1);
        xml.push_str(&format!(
            r#"<w:style w:type="paragraph" w:styleId="Heading{lvl}"><w:name w:val="heading {lvl}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="{before}" w:after="{after}"/><w:ind w:firstLine="0" w:firstLineChars="0"/><w:outlineLvl w:val="{outline_lvl}"/></w:pPr><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}" w:cs="{lat}"/>{bold_xml}<w:color w:val="{col}"/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/></w:rPr></w:style>"#,
            lvl = h.level,
            lat = escape_attr(&theme.fonts.heading_latin),
            cjk = escape_attr(&theme.fonts.heading_cjk),
            col = escape_attr(&h.color_hex),
        ));
    }

    // Caption style (centered, slightly smaller; strict ECMA-376 CT_PPr child order).
    // Note: `<w:keepNext/>` is emitted selectively on Table captions in `document.rs`
    // so Figure captions (which sit BELOW images) don't glue images to unrelated following body text.
    xml.push_str(&format!(
        r#"<w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="caption"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="80" w:after="80"/><w:ind w:firstLine="0" w:firstLineChars="0"/><w:jc w:val="center"/></w:pPr><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:b/><w:bCs/><w:sz w:val="{caption_sz_half_pt}"/><w:szCs w:val="{caption_sz_half_pt}"/></w:rPr></w:style>"#,
        lat = escape_attr(&theme.fonts.heading_latin),
        cjk = escape_attr(&theme.fonts.heading_cjk),
    ));

    // CodeBlock style (strict ECMA-376 CT_PPr order: pBdr -> shd -> spacing -> ind)
    xml.push_str(&format!(
        r#"<w:style w:type="paragraph" w:styleId="CodeBlock"><w:name w:val="Code Block"/><w:basedOn w:val="Normal"/><w:pPr><w:pBdr><w:top w:val="single" w:sz="4" w:space="4" w:color="{bdr}"/><w:left w:val="single" w:sz="4" w:space="6" w:color="{bdr}"/><w:bottom w:val="single" w:sz="4" w:space="4" w:color="{bdr}"/><w:right w:val="single" w:sz="4" w:space="6" w:color="{bdr}"/></w:pBdr><w:shd w:val="clear" w:color="auto" w:fill="{bg}"/><w:spacing w:before="80" w:after="80" w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0" w:firstLineChars="0" w:left="180" w:right="180"/></w:pPr><w:rPr><w:rFonts w:ascii="{lat}" w:hAnsi="{lat}" w:eastAsia="{cjk}"/><w:sz w:val="{code_sz_half_pt}"/><w:szCs w:val="{code_sz_half_pt}"/></w:rPr></w:style>"#,
        bg = escape_attr(&theme.code.background_hex),
        bdr = escape_attr(&theme.code.border_hex),
        lat = escape_attr(&theme.fonts.mono_latin),
        cjk = escape_attr(&theme.fonts.mono_cjk),
    ));

    xml.push_str("</w:styles>");
    xml
}

pub(crate) fn pt_to_half_pt(pt: f64) -> u32 {
    (pt * 2.0).round().max(2.0) as u32
}

pub(crate) fn pt_to_twips(pt: f64) -> u32 {
    (pt * 20.0).round().max(0.0) as u32
}

pub(crate) fn pt_to_eighths(pt: f64) -> u32 {
    (pt * 8.0).round().max(2.0) as u32
}

pub(crate) fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Strip XML 1.0 illegal control characters so Word never flags corrupt DOCX
            '\u{0000}'..='\u{0008}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000E}'..='\u{001F}'
            | '\u{FFFE}'
            | '\u{FFFF}' => {}
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn escape_attr(s: &str) -> String {
    escape_text(s)
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
