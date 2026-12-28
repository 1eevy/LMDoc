use crate::ThemeSpec;

fn sanitize_css_comment(raw: &str) -> String {
    raw.replace("*/", "* /")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn escape_css_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out
}

/// Compiles a `ThemeSpec` into CSS custom properties consumed by the ProseMirror A4 view.
pub fn to_css_variables(theme: &ThemeSpec) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "/* LMDoc ThemeSpec: {} ({}) */\n",
        sanitize_css_comment(&theme.name),
        sanitize_css_comment(&theme.id)
    ));
    out.push_str(":root {\n");
    out.push_str(&format!("  --lmdoc-paper-width: {}mm;\n", theme.paper.width_mm));
    out.push_str(&format!("  --lmdoc-paper-height: {}mm;\n", theme.paper.height_mm));
    out.push_str(&format!("  --lmdoc-margin-top: {}mm;\n", theme.paper.margin_top_mm));
    out.push_str(&format!("  --lmdoc-margin-bottom: {}mm;\n", theme.paper.margin_bottom_mm));
    out.push_str(&format!("  --lmdoc-margin-left: {}mm;\n", theme.paper.margin_left_mm));
    out.push_str(&format!("  --lmdoc-margin-right: {}mm;\n", theme.paper.margin_right_mm));
    out.push_str(&format!(
        "  --lmdoc-font-body: \"{}\", \"{}\", serif;\n",
        escape_css_string(&theme.fonts.body_latin),
        escape_css_string(&theme.fonts.body_cjk)
    ));
    out.push_str(&format!(
        "  --lmdoc-font-heading: \"{}\", \"{}\", sans-serif;\n",
        escape_css_string(&theme.fonts.heading_latin),
        escape_css_string(&theme.fonts.heading_cjk)
    ));
    out.push_str(&format!(
        "  --lmdoc-font-mono: \"{}\", \"{}\", monospace;\n",
        escape_css_string(&theme.fonts.mono_latin),
        escape_css_string(&theme.fonts.mono_cjk)
    ));
    out.push_str(&format!("  --lmdoc-body-size: {}pt;\n", theme.body.font_size_pt));
    out.push_str(&format!("  --lmdoc-body-line-height: {};\n", theme.body.line_height_multiple));
    out.push_str(&format!("  --lmdoc-body-indent: {}em;\n", theme.body.first_line_indent_chars));
    out.push_str(&format!("  --lmdoc-body-space-after: {}pt;\n", theme.body.space_after_pt));
    out.push_str(&format!("  --lmdoc-body-color: #{};\n", theme.body.text_color_hex));
    out.push_str(&format!(
        "  --lmdoc-body-align: {};\n",
        if theme.body.justify { "justify" } else { "left" }
    ));

    for h in &theme.headings {
        out.push_str(&format!("  --lmdoc-h{}-size: {}pt;\n", h.level, h.font_size_pt));
        out.push_str(&format!(
            "  --lmdoc-h{}-weight: {};\n",
            h.level,
            if h.bold { "700" } else { "400" }
        ));
        out.push_str(&format!("  --lmdoc-h{}-color: #{};\n", h.level, h.color_hex));
        out.push_str(&format!("  --lmdoc-h{}-space-before: {}pt;\n", h.level, h.space_before_pt));
        out.push_str(&format!("  --lmdoc-h{}-space-after: {}pt;\n", h.level, h.space_after_pt));
    }

    out.push_str(&format!(
        "  --lmdoc-table-border-color: #{};\n",
        theme.table.border_color_hex
    ));
    out.push_str(&format!(
        "  --lmdoc-table-header-bg: {};\n",
        theme
            .table
            .header_fill_hex
            .as_deref()
            .map(|h| format!("#{h}"))
            .unwrap_or_else(|| "transparent".to_string())
    ));
    out.push_str(&format!("  --lmdoc-table-font-size: {}pt;\n", theme.table.font_size_pt));
    out.push_str(&format!("  --lmdoc-code-size: {}pt;\n", theme.code.font_size_pt));
    out.push_str(&format!("  --lmdoc-code-bg: #{};\n", theme.code.background_hex));
    out.push_str(&format!("  --lmdoc-code-border: #{};\n", theme.code.border_hex));
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use crate::presets::academic_preset;

    #[test]
    fn emits_expected_css_variables() {
        let css = academic_preset().to_css();
        assert!(css.contains("--lmdoc-paper-width: 210mm;"));
        assert!(css.contains("--lmdoc-font-body: \"Times New Roman\", \"SimSun\", serif;"));
    }
}
