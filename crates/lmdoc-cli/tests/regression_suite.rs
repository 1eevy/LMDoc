use lmdoc_cleaner::{CleanOptions, clean_markdown};
use lmdoc_docx::{DocxOptions, compile_to_bytes};
use lmdoc_theme::builtin_presets;
use std::io::{Cursor, Read};
use std::path::PathBuf;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("fixtures")
}

#[test]
fn all_fixtures_compile_cleanly_across_all_themes() {
    let dir = fixtures_dir();
    let presets = builtin_presets();
    let entries: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("fixtures dir must exist")
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("md"))
        .collect();

    assert!(
        entries.len() >= 4,
        "expected at least 4 regression fixtures, found {}",
        entries.len()
    );

    for md_path in &entries {
        let raw = std::fs::read_to_string(md_path).unwrap();
        let cleaned = clean_markdown(&raw, &CleanOptions::default());
        assert!(
            cleaned.document.validate().is_ok(),
            "AST validation failed for {}",
            md_path.display()
        );

        for theme in &presets {
            let bytes = compile_to_bytes(
                &cleaned.document,
                theme,
                &DocxOptions {
                    reference_docx: None,
                    base_dir: Some(dir.clone()),
                },
            )
            .unwrap_or_else(|e| {
                panic!(
                    "DOCX compile failed for {} with theme {}: {e}",
                    md_path.display(),
                    theme.id
                )
            });

            let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            let mut doc_xml = String::new();
            zip.by_name("word/document.xml")
                .unwrap()
                .read_to_string(&mut doc_xml)
                .unwrap();

            assert!(!doc_xml.contains("<think>"), "leaked <think> in {}", md_path.display());
            assert!(!doc_xml.contains("†source】"), "leaked citation in {}", md_path.display());
            assert!(!doc_xml.contains("**“"), "leaked CJK bold in {}", md_path.display());
            assert!(zip.by_name("word/styles.xml").is_ok());
            assert!(zip.by_name("[Content_Types].xml").is_ok());
            assert!(zip.by_name("word/footer1.xml").is_ok());
        }
    }
}

#[test]
fn deepseek_fixture_verifies_footnotes_accents_links_and_escaped_currency() {
    let raw = std::fs::read_to_string(fixtures_dir().join("deepseek_r1_sample.md")).unwrap();
    let cleaned = clean_markdown(&raw, &CleanOptions::default());
    let theme = lmdoc_theme::load_preset("academic").unwrap();
    let bytes = compile_to_bytes(&cleaned.document, &theme, &DocxOptions::default()).unwrap();

    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut doc_xml = String::new();
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut doc_xml)
        .unwrap();

    assert!(doc_xml.contains("$12.50"));
    assert!(doc_xml.contains("<m:acc>"));
    assert!(doc_xml.contains("<m:bar>"));
    assert!(doc_xml.contains("<w:footnoteReference w:id=\"1\"/>"));
    assert!(doc_xml.contains("<w:hyperlink "));
    assert!(zip.by_name("word/footnotes.xml").is_ok());
}

#[test]
fn latex_and_tables_torture_verifies_math_pipes_borderless_and_rich_html_tables() {
    let raw =
        std::fs::read_to_string(fixtures_dir().join("latex_and_tables_torture.md")).unwrap();
    let cleaned = clean_markdown(&raw, &CleanOptions::default());
    assert!(cleaned.document.validate().is_ok());

    let theme = lmdoc_theme::load_preset("academic").unwrap();
    let bytes = compile_to_bytes(&cleaned.document, &theme, &DocxOptions::default()).unwrap();

    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut doc_xml = String::new();
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut doc_xml)
        .unwrap();

    // 1. Unescaped currency `$19.99 至 $49.99` preserved as plain text, NOT misparsed as OMML
    assert!(doc_xml.contains("$19.99 至 $49.99"));
    // 2. Advanced LaTeX -> native OMML (ℝ, ℒ, limLow, limUpp, bar bot, bold sty, spaces in \text)
    assert!(doc_xml.contains("ℝ"));
    assert!(doc_xml.contains("ℒ"));
    assert!(doc_xml.contains("<m:limLow>"));
    assert!(doc_xml.contains("<m:limUpp>"));
    assert!(doc_xml.contains(r#"<m:pos m:val="bot"/>"#));
    assert!(doc_xml.contains(r#"<m:sty m:val="b"/>"#));
    assert!(doc_xml.contains("Initial State"));
    assert!(doc_xml.contains("Ground State"));
    assert!(doc_xml.contains("迭代收敛"));
    // 3. Borderless table with math pipes (`\|x\|_2`, `|x_i|`, `P(A \mid B)`) intact & non-duplicated SEQ caption
    assert!(doc_xml.contains("SEQ Table"));
    assert!(doc_xml.contains("：无边框表格中嵌套范数与绝对值竖线测试"));
    assert!(!doc_xml.contains("1表 1"));
    assert!(doc_xml.contains("‖"));
    // 4. Rich HTML table caption, vMerge continuation, sub/sup, and list items
    assert!(doc_xml.contains("：HTML 复杂合并单元格与富文本容错测试"));
    assert!(doc_xml.contains(r#"<w:vMerge w:val="restart"/>"#));
    assert!(doc_xml.contains("<w:vMerge/>"));
    assert!(doc_xml.contains(r#"<w:vertAlign w:val="subscript"/>"#));
    assert!(doc_xml.contains(r#"<w:vertAlign w:val="superscript"/>"#));
}

#[test]
fn ast_json_roundtrip_callout_highlight_and_nested_list() {
    use lmdoc_ast::{BlockNode, CalloutKind, Document, InlineNode, ListItem, Mark};

    let doc = Document::new(vec![
        BlockNode::Callout {
            kind: CalloutKind::Tip,
            title: Some("闭环校验".to_string()),
            content: vec![BlockNode::Paragraph {
                align: None,
                content: vec![
                    InlineNode::plain("包含 "),
                    InlineNode::marked(
                        "高亮关键词",
                        vec![Mark::Highlight {
                            color: "#FEF08A".to_string(),
                        }],
                    ),
                ],
            }],
        },
        BlockNode::BulletList {
            items: vec![ListItem {
                content: vec![
                    BlockNode::Paragraph {
                        align: None,
                        content: vec![InlineNode::plain("一级列表")],
                    },
                    BlockNode::BulletList {
                        items: vec![ListItem::from_inlines(vec![InlineNode::plain("二级嵌套列表")])],
                    },
                ],
            }],
        },
    ]);

    let json = doc.to_json_pretty().unwrap();
    let reparsed: Document = serde_json::from_str(&json).unwrap();
    assert_eq!(doc, reparsed);

    let theme = lmdoc_theme::load_preset("academic").unwrap();
    let bytes = compile_to_bytes(&reparsed, &theme, &DocxOptions::default()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut doc_xml = String::new();
    zip.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut doc_xml)
        .unwrap();

    // Callout body inherits tint shading (appears at least twice: title + body)
    assert!(doc_xml.matches(r#"w:fill="ECFDF5""#).count() >= 2);
    // Highlight mark emitted as run shading
    assert!(doc_xml.contains(r#"w:fill="FEF08A""#));
    // Nested list emits ilvl="1"
    assert!(doc_xml.contains(r#"<w:ilvl w:val="1"/>"#));
}
