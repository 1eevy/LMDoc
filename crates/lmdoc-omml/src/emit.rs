use crate::OmmlOptions;
use crate::parser::{MathNode, MatrixAlign, RunStyle};

pub fn emit_omml(nodes: &[MathNode], opts: &OmmlOptions) -> String {
    let mut inner = String::new();
    emit_nodes(nodes, opts, &mut inner);
    if opts.display_mode {
        format!("<m:oMathPara><m:oMath>{inner}</m:oMath></m:oMathPara>")
    } else {
        format!("<m:oMath>{inner}</m:oMath>")
    }
}

fn emit_nodes(nodes: &[MathNode], opts: &OmmlOptions, out: &mut String) {
    for node in nodes {
        emit_node(node, opts, out);
    }
}

fn emit_node(node: &MathNode, opts: &OmmlOptions, out: &mut String) {
    match node {
        MathNode::Run { text, style } => emit_run(text, *style, opts, out),
        MathNode::Group(children) => emit_nodes(children, opts, out),
        MathNode::BorderBox(children) => {
            out.push_str("<m:borderBox><m:e>");
            emit_nodes(children, opts, out);
            out.push_str("</m:e></m:borderBox>");
        }
        MathNode::Frac { num, den } => {
            out.push_str("<m:f><m:num>");
            emit_nodes(num, opts, out);
            out.push_str("</m:num><m:den>");
            emit_nodes(den, opts, out);
            out.push_str("</m:den></m:f>");
        }
        MathNode::Binom { num, den } => {
            out.push_str(
                r#"<m:d><m:dPr><m:begChr m:val="("/><m:endChr m:val=")"/></m:dPr><m:e><m:f><m:fPr><m:type m:val="noBar"/></m:fPr><m:num>"#,
            );
            emit_nodes(num, opts, out);
            out.push_str("</m:num><m:den>");
            emit_nodes(den, opts, out);
            out.push_str("</m:den></m:f></m:e></m:d>");
        }
        MathNode::Sqrt { deg, rad } => {
            out.push_str("<m:rad>");
            if let Some(d) = deg {
                out.push_str("<m:deg>");
                emit_nodes(d, opts, out);
                out.push_str("</m:deg>");
            } else {
                out.push_str("<m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/>");
            }
            out.push_str("<m:e>");
            emit_nodes(rad, opts, out);
            out.push_str("</m:e></m:rad>");
        }
        MathNode::Accent { chr, base } => {
            out.push_str(&format!(
                r#"<m:acc><m:accPr><m:chr m:val="{}"/></m:accPr><m:e>"#,
                escape_xml_attr(chr)
            ));
            emit_nodes(base, opts, out);
            out.push_str("</m:e></m:acc>");
        }
        MathNode::Bar { top, base } => {
            let pos = if *top { "top" } else { "bot" };
            out.push_str(&format!(
                r#"<m:bar><m:barPr><m:pos m:val="{pos}"/></m:barPr><m:e>"#
            ));
            emit_nodes(base, opts, out);
            out.push_str("</m:e></m:bar>");
        }
        MathNode::GroupChr { chr, pos_top, base } => {
            let pos = if *pos_top { "top" } else { "bot" };
            let vert_jc = if *pos_top { "bot" } else { "top" };
            out.push_str(&format!(
                r#"<m:groupChr><m:groupChrPr><m:chr m:val="{}"/><m:pos m:val="{pos}"/><m:vertJc m:val="{vert_jc}"/></m:groupChrPr><m:e>"#,
                escape_xml_attr(chr)
            ));
            emit_nodes(base, opts, out);
            out.push_str("</m:e></m:groupChr>");
        }
        MathNode::LimLow { base, lim } => {
            out.push_str("<m:limLow><m:e>");
            emit_nodes(base, opts, out);
            out.push_str("</m:e><m:lim>");
            emit_nodes(lim, opts, out);
            out.push_str("</m:lim></m:limLow>");
        }
        MathNode::LimUpp { base, lim } => {
            out.push_str("<m:limUpp><m:e>");
            emit_nodes(base, opts, out);
            out.push_str("</m:e><m:lim>");
            emit_nodes(lim, opts, out);
            out.push_str("</m:lim></m:limUpp>");
        }
        MathNode::Sub { base, sub } => {
            out.push_str("<m:sSub><m:e>");
            emit_node(base, opts, out);
            out.push_str("</m:e><m:sub>");
            emit_nodes(sub, opts, out);
            out.push_str("</m:sub></m:sSub>");
        }
        MathNode::Sup { base, sup } => {
            out.push_str("<m:sSup><m:e>");
            emit_node(base, opts, out);
            out.push_str("</m:e><m:sup>");
            emit_nodes(sup, opts, out);
            out.push_str("</m:sup></m:sSup>");
        }
        MathNode::SubSup { base, sub, sup } => {
            out.push_str("<m:sSubSup><m:e>");
            emit_node(base, opts, out);
            out.push_str("</m:e><m:sub>");
            emit_nodes(sub, opts, out);
            out.push_str("</m:sub><m:sup>");
            emit_nodes(sup, opts, out);
            out.push_str("</m:sup></m:sSubSup>");
        }
        MathNode::Nary { op, sub, sup, expr } => {
            out.push_str("<m:nary><m:naryPr>");
            out.push_str(&format!("<m:chr m:val=\"{}\"/>", escape_xml_attr(op)));
            if sub.is_none() {
                out.push_str("<m:subHide m:val=\"1\"/>");
            }
            if sup.is_none() {
                out.push_str("<m:supHide m:val=\"1\"/>");
            }
            out.push_str("</m:naryPr><m:sub>");
            if let Some(s) = sub {
                emit_nodes(s, opts, out);
            }
            out.push_str("</m:sub><m:sup>");
            if let Some(p) = sup {
                emit_nodes(p, opts, out);
            }
            out.push_str("</m:sup><m:e>");
            if expr.is_empty() {
                // Emit an invisible hair-space run so Word never displays a dotted empty box
                emit_run("\u{200A}", RunStyle::Plain, opts, out);
            } else {
                emit_nodes(expr, opts, out);
            }
            out.push_str("</m:e></m:nary>");
        }
        MathNode::Delim { beg, end, content } => {
            // Inline delimiters without tall structures (e.g. `\left\| m_i \right\|`, `\left| x \right|`)
            // are emitted as plain runs so WPS Writer (KingsoftMath) and Word never drop them.
            if !opts.display_mode && !contains_tall_structure(content) {
                if !beg.is_empty() {
                    emit_run(beg, RunStyle::Plain, opts, out);
                }
                emit_nodes(content, opts, out);
                if !end.is_empty() {
                    emit_run(end, RunStyle::Plain, opts, out);
                }
            } else {
                out.push_str("<m:d><m:dPr>");
                out.push_str(&format!("<m:begChr m:val=\"{}\"/>", escape_xml_attr(beg)));
                out.push_str(&format!("<m:endChr m:val=\"{}\"/>", escape_xml_attr(end)));
                out.push_str("<m:grow m:val=\"1\"/>");
                emit_ctrl_pr(opts, out);
                out.push_str("</m:dPr><m:e>");
                emit_nodes(content, opts, out);
                out.push_str("</m:e></m:d>");
            }
        }
        MathNode::Matrix {
            beg,
            end,
            align,
            rows,
        } => {
            let wrap = beg.is_some() || end.is_some();
            let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
            let jc = match align {
                MatrixAlign::Center => "center",
                MatrixAlign::Left => "left",
            };

            if wrap {
                out.push_str("<m:d><m:dPr>");
                out.push_str(&format!(
                    "<m:begChr m:val=\"{}\"/>",
                    escape_xml_attr(beg.as_deref().unwrap_or(""))
                ));
                out.push_str(&format!(
                    "<m:endChr m:val=\"{}\"/>",
                    escape_xml_attr(end.as_deref().unwrap_or(""))
                ));
                out.push_str("<m:grow m:val=\"1\"/>");
                emit_ctrl_pr(opts, out);
                out.push_str("</m:dPr><m:e>");
            }
            out.push_str(&format!(
                r#"<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val="{max_cols}"/><m:mcJc m:val="{jc}"/></m:mcPr></m:mc></m:mcs></m:mPr>"#
            ));
            for row in rows {
                out.push_str("<m:mr>");
                for col_idx in 0..max_cols {
                    out.push_str("<m:e>");
                    if let Some(cell) = row.get(col_idx) {
                        emit_nodes(cell, opts, out);
                    }
                    out.push_str("</m:e>");
                }
                out.push_str("</m:mr>");
            }
            out.push_str("</m:m>");
            if wrap {
                out.push_str("</m:e></m:d>");
            }
        }
    }
}

fn emit_run(text: &str, style: RunStyle, opts: &OmmlOptions, out: &mut String) {
    let has_cjk = text.chars().any(is_cjk_char);
    out.push_str("<m:r>");
    match (style, has_cjk) {
        (RunStyle::Bold, _) => out.push_str(r#"<m:rPr><m:sty m:val="b"/></m:rPr>"#),
        (RunStyle::Plain, _) | (_, true) => out.push_str("<m:rPr><m:nor/></m:rPr>"),
        (RunStyle::MathItalic, false) => {}
    }
    out.push_str("<w:rPr><w:rFonts w:ascii=\"");
    out.push_str(&escape_xml_attr(&opts.math_font));
    out.push_str("\" w:hAnsi=\"");
    out.push_str(&escape_xml_attr(&opts.math_font));
    if has_cjk {
        out.push_str("\" w:eastAsia=\"");
        out.push_str(&escape_xml_attr(&opts.cjk_font));
    }
    out.push_str("\"/>");
    if style == RunStyle::Bold {
        out.push_str("<w:b/><w:bCs/>");
    }
    out.push_str("</w:rPr><m:t xml:space=\"preserve\">");
    out.push_str(&escape_xml_text(text));
    out.push_str("</m:t></m:r>");
}

fn emit_ctrl_pr(opts: &OmmlOptions, out: &mut String) {
    out.push_str("<m:ctrlPr><w:rPr><w:rFonts w:ascii=\"");
    out.push_str(&escape_xml_attr(&opts.math_font));
    out.push_str("\" w:hAnsi=\"");
    out.push_str(&escape_xml_attr(&opts.math_font));
    out.push_str("\"/></w:rPr></m:ctrlPr>");
}

fn contains_tall_structure(nodes: &[MathNode]) -> bool {
    nodes.iter().any(|n| match n {
        MathNode::Frac { .. } | MathNode::Binom { .. } | MathNode::Matrix { .. } => true,
        MathNode::Group(ch) | MathNode::BorderBox(ch) => contains_tall_structure(ch),
        MathNode::Delim { content, .. } => contains_tall_structure(content),
        MathNode::Sqrt { rad, .. } => contains_tall_structure(rad),
        MathNode::Accent { base, .. }
        | MathNode::Bar { base, .. }
        | MathNode::GroupChr { base, .. } => contains_tall_structure(base),
        MathNode::LimLow { base, lim } | MathNode::LimUpp { base, lim } => {
            contains_tall_structure(base) || contains_tall_structure(lim)
        }
        MathNode::Sub { base, sub } => {
            contains_tall_structure(&[*base.clone()]) || contains_tall_structure(sub)
        }
        MathNode::Sup { base, sup } => {
            contains_tall_structure(&[*base.clone()]) || contains_tall_structure(sup)
        }
        MathNode::SubSup { base, sub, sup } => {
            contains_tall_structure(&[*base.clone()])
                || contains_tall_structure(sub)
                || contains_tall_structure(sup)
        }
        MathNode::Nary { expr, .. } => contains_tall_structure(expr),
        MathNode::Run { .. } => false,
    })
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3000..=0x303F | 0xFF00..=0xFFEF
    )
}

fn escape_xml_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Strip XML 1.0 illegal control characters so Word never flags corrupt OMML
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

fn escape_xml_attr(s: &str) -> String {
    escape_xml_text(s)
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
