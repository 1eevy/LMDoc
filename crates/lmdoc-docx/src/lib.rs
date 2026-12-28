//! Native OOXML (`.docx`) compiler for LMDoc.
//!
//! Compiles `lmdoc_ast::Document` + `lmdoc_theme::ThemeSpec` directly into a clean,
//! Word/WPS-compliant `.docx` archive with:
//! - Explicit Latin (`w:ascii`, `w:hAnsi`) + East Asian (`w:eastAsia`) dual font bindings
//! - Native Word-editable OMML math (`lmdoc-omml`) with safe fallback
//! - Production tables (`<w:tblHeader/>`, `<w:cantSplit/>`, full `gridSpan`/`vMerge` 2D grid, three-line borders, weighted column widths)
//! - Native `Heading1`..`Heading4` outline styles, automatic ThemeSpec numbering, `SEQ` caption fields
//! - Native `word/footnotes.xml`, external `w:hyperlink` relationships, `PAGE`/`NUMPAGES` footer fields, and embedded PNG/JPEG images
//! - Optional `reference.docx` template skeleton injection

pub mod document;
pub mod media;
pub mod package;
pub mod styles;

use lmdoc_ast::Document;
use lmdoc_theme::ThemeSpec;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DocxError {
    #[error("document validation failed: {0}")]
    Validation(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP packaging error: {0}")]
    Zip(#[from] zip::result::ZipError),
}

#[derive(Debug, Clone, Default)]
pub struct DocxOptions {
    /// Optional path to a custom `reference.docx` master template.
    pub reference_docx: Option<PathBuf>,
    /// Optional base directory for resolving relative image paths in `Figure` nodes.
    pub base_dir: Option<PathBuf>,
}

/// Compiles a `Document` and `ThemeSpec` into `.docx` bytes in memory.
pub fn compile_to_bytes(
    doc: &Document,
    theme: &ThemeSpec,
    opts: &DocxOptions,
) -> Result<Vec<u8>, DocxError> {
    if let Err(errs) = doc.validate() {
        let msg = errs
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(DocxError::Validation(msg));
    }

    let emitted = document::emit_document_xml(doc, theme, opts.base_dir.as_deref());
    let styles_xml = styles::emit_styles_xml(theme);

    if let Some(ref_path) = &opts.reference_docx {
        package::build_from_reference(ref_path, &emitted)
    } else {
        package::build_standalone(&emitted, &styles_xml, theme)
    }
}

/// Compiles a `Document` and writes the resulting `.docx` file to `output_path`.
pub fn compile_to_file(
    doc: &Document,
    theme: &ThemeSpec,
    opts: &DocxOptions,
    output_path: &Path,
) -> Result<(), DocxError> {
    let bytes = compile_to_bytes(doc, theme, opts)?;
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(output_path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lmdoc_ast::{BlockNode, InlineNode, Mark, TableCell, TableRow};
    use lmdoc_theme::presets::academic_preset;
    use std::io::Cursor;

    #[test]
    fn generates_valid_docx_with_omml_vmerge_footnotes_and_hyperlinks() {
        let doc = Document::new(vec![
            BlockNode::Heading {
                level: 1,
                align: None,
                content: vec![InlineNode::plain("实验结果与分析")],
            },
            BlockNode::Paragraph {
                align: None,
                content: vec![
                    InlineNode::plain("根据能量守恒定律 "),
                    InlineNode::MathInline {
                        latex: r"E = \frac{1}{2} m v^2".to_string(),
                    },
                    InlineNode::plain("，"),
                    InlineNode::marked(
                        "参考文档",
                        vec![Mark::Link {
                            href: "https://example.org/spec".to_string(),
                            title: None,
                        }],
                    ),
                    InlineNode::Footnote {
                        id: "1".to_string(),
                        content: "详细推导见附录 A。".to_string(),
                    },
                ],
            },
            BlockNode::Table {
                caption: Some("表 1：合并单元格测试".to_string()),
                rows: vec![
                    TableRow {
                        is_header: true,
                        cells: vec![
                            TableCell {
                                colspan: 1,
                                rowspan: 2,
                                ..TableCell::text("模块")
                            },
                            TableCell {
                                colspan: 2,
                                rowspan: 1,
                                ..TableCell::text("指标")
                            },
                        ],
                    },
                    TableRow {
                        is_header: true,
                        cells: vec![TableCell::text("目标"), TableCell::text("实测")],
                    },
                    TableRow {
                        is_header: false,
                        cells: vec![
                            TableCell::text("清洗器"),
                            TableCell::text("100%"),
                            TableCell::text("通过"),
                        ],
                    },
                ],
            },
        ]);

        let bytes = compile_to_bytes(&doc, &academic_preset(), &DocxOptions::default()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();

        let mut doc_xml = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("word/document.xml").unwrap(), &mut doc_xml).unwrap();
        let mut fn_xml = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("word/footnotes.xml").unwrap(), &mut fn_xml).unwrap();
        let mut rels_xml = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("word/_rels/document.xml.rels").unwrap(), &mut rels_xml).unwrap();

        assert!(doc_xml.contains("<m:oMath>"));
        assert!(doc_xml.contains("<w:tblHeader/>"));
        assert!(doc_xml.contains("<w:vMerge w:val=\"restart\"/>"));
        assert!(doc_xml.contains("<w:vMerge/>")); // continuation cell properly emitted!
        assert!(doc_xml.contains("<w:footnoteReference w:id=\"1\"/>"));
        assert!(doc_xml.contains("<w:hyperlink "));
        assert!(fn_xml.contains("详细推导见附录 A。"));
        assert!(rels_xml.contains("https://example.org/spec"));
    }

    #[test]
    fn h2_root_numbering_shifts_and_table_header_keeps_next_with_readable_narrow_col() {
        let doc = Document::new(vec![
            BlockNode::Heading {
                level: 2,
                align: None,
                content: vec![InlineNode::plain("核心架构")],
            },
            BlockNode::Heading {
                level: 3,
                align: None,
                content: vec![InlineNode::plain("多尺度耦合模块")],
            },
            BlockNode::Table {
                caption: None,
                rows: vec![
                    TableRow {
                        is_header: true,
                        cells: vec![
                            TableCell::text("编号"),
                            TableCell::text("数学表达与详细验收准则说明文字非常长用于测试窄列保护"),
                        ],
                    },
                    TableRow {
                        is_header: false,
                        cells: vec![
                            TableCell::text("I1"),
                            TableCell::text("所有体素和子体素必须严格满足零泄漏与能量守恒的数值条件"),
                        ],
                    },
                ],
            },
        ]);

        let bytes = compile_to_bytes(&doc, &academic_preset(), &DocxOptions::default()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut doc_xml = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("word/document.xml").unwrap(), &mut doc_xml).unwrap();

        assert!(doc_xml.contains(">1 </w:t>") || doc_xml.contains("1 核心架构"), "H2 root should start at 1, not 1.1");
        assert!(!doc_xml.contains("1.1 核心架构"), "H2 root must not emit phantom 1.1");
        assert!(doc_xml.contains("1.1 多尺度耦合模块") || doc_xml.contains(">1.1 </w:t>"));
        assert!(doc_xml.contains("<w:keepNext/>"), "table header cells must emit <w:keepNext/>");
        // Verify first gridCol is at least 1150 twips (not crushed to 600)
        let first_col_marker = r#"<w:gridCol w:w=""#;
        let start = doc_xml.find(first_col_marker).unwrap() + first_col_marker.len();
        let end = doc_xml[start..].find('"').unwrap() + start;
        let first_w: u32 = doc_xml[start..end].parse().unwrap();
        assert!(first_w >= 1150, "narrow column width {first_w} should be >= 1150 twips");
    }
}
