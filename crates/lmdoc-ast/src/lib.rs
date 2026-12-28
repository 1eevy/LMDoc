//! Single-source-of-truth Semantic AST for LMDoc.
//!
//! Mirrors the constrained 14-node ProseMirror Schema so the cleaner, frontend editor,
//! theme engine, and DOCX/PDF exporters all operate on the exact same semantic tree.

pub mod validate;

use serde::{Deserialize, Serialize};

pub use validate::{ValidationError, validate_document};

/// Root document node (`doc`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default = "default_doc_type")]
    pub r#type: String,
    #[serde(default, skip_serializing_if = "DocumentMeta::is_empty")]
    pub meta: DocumentMeta,
    #[serde(default)]
    pub content: Vec<BlockNode>,
}

fn default_doc_type() -> String {
    "doc".to_string()
}

impl Document {
    pub fn new(content: Vec<BlockNode>) -> Self {
        Self {
            r#type: default_doc_type(),
            meta: DocumentMeta::default(),
            content,
        }
    }

    pub fn validate(&self) -> Result<(), Vec<ValidationError>> {
        validate_document(self)
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

/// Optional document-level metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DocumentMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_id: Option<String>,
}

impl DocumentMeta {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.author.is_none() && self.theme_id.is_none()
    }
}

/// Constrained block-level semantic nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockNode {
    /// Section heading (level 1..=4).
    Heading {
        level: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<TextAlign>,
        #[serde(default)]
        content: Vec<InlineNode>,
    },
    /// Standard body paragraph.
    Paragraph {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<TextAlign>,
        #[serde(default)]
        content: Vec<InlineNode>,
    },
    /// Unordered bullet list.
    BulletList {
        items: Vec<ListItem>,
    },
    /// Ordered numbered list.
    OrderedList {
        #[serde(default = "default_list_start")]
        start: u32,
        items: Vec<ListItem>,
    },
    /// Block quotation.
    Blockquote {
        content: Vec<BlockNode>,
    },
    /// Semantic callout box (note/tip/warning/important).
    Callout {
        kind: CalloutKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        content: Vec<BlockNode>,
    },
    /// Fenced or indented source code block.
    CodeBlock {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        code: String,
    },
    /// Display-mode LaTeX math block (`math_block`).
    MathBlock {
        latex: String,
    },
    /// Structured table supporting colspan/rowspan, header rows, and caption.
    Table {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        rows: Vec<TableRow>,
    },
    /// Image or diagram figure with optional caption, layout attributes, and editable source (e.g., Mermaid).
    Figure {
        src: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagram_kind: Option<DiagramKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagram_source: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width_pct: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<TextAlign>,
    },
    /// Explicit manual page break (`page_break`).
    PageBreak,
}

fn default_list_start() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListItem {
    pub content: Vec<BlockNode>,
}

impl ListItem {
    pub fn from_inlines(inlines: Vec<InlineNode>) -> Self {
        Self {
            content: vec![BlockNode::Paragraph {
                align: None,
                content: inlines,
            }],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalloutKind {
    Note,
    Tip,
    Warning,
    Important,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagramKind {
    Mermaid,
    Svg,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    #[serde(default)]
    pub is_header: bool,
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    #[serde(default = "default_span")]
    pub colspan: u32,
    #[serde(default = "default_span")]
    pub rowspan: u32,
    #[serde(default)]
    pub align: TextAlign,
    #[serde(default)]
    pub content: Vec<InlineNode>,
}

fn default_span() -> u32 {
    1
}

impl TableCell {
    pub fn text(s: impl Into<String>) -> Self {
        Self {
            colspan: 1,
            rowspan: 1,
            align: TextAlign::Left,
            content: vec![InlineNode::plain(s)],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Constrained inline semantic nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InlineNode {
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        marks: Vec<Mark>,
    },
    MathInline {
        latex: String,
    },
    Footnote {
        id: String,
        content: String,
    },
    HardBreak,
}

impl InlineNode {
    pub fn plain(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            marks: Vec::new(),
        }
    }

    pub fn marked(text: impl Into<String>, marks: Vec<Mark>) -> Self {
        Self::Text {
            text: text.into(),
            marks,
        }
    }
}

/// Constrained inline marks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Link {
        href: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Superscript,
    Subscript,
    TextColor {
        color: String,
    },
    Highlight {
        color: String,
    },
    FontFamily {
        family: String,
    },
    FontSize {
        size: String,
    },
}

/// Extract plain text from a slice of inline nodes (useful for captions, widths, TOC).
pub fn inlines_to_plain_text(inlines: &[InlineNode]) -> String {
    let mut out = String::new();
    for node in inlines {
        match node {
            InlineNode::Text { text, .. } => out.push_str(text),
            InlineNode::MathInline { latex } => out.push_str(latex),
            InlineNode::Footnote { id, .. } => {
                out.push('[');
                out.push_str(id);
                out.push(']');
            }
            InlineNode::HardBreak => out.push('\n'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_prosemirror_json() {
        let doc = Document::new(vec![
            BlockNode::Heading {
                level: 1,
                align: Some(TextAlign::Center),
                content: vec![InlineNode::plain("研究背景")],
            },
            BlockNode::Paragraph {
                align: None,
                content: vec![
                    InlineNode::marked("重要结论", vec![Mark::Bold]),
                    InlineNode::plain("：能量满足 "),
                    InlineNode::MathInline {
                        latex: "E = mc^2".to_string(),
                    },
                ],
            },
        ]);

        assert!(doc.validate().is_ok());
        let json = doc.to_json_pretty().unwrap();
        let parsed: Document = serde_json::from_str(&json).unwrap();
        assert_eq!(doc, parsed);
    }
}
