use crate::{BlockNode, Document, InlineNode};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidationError {
    #[error("document root type must be 'doc', found '{0}'")]
    InvalidRootType(String),
    #[error("heading level {0} out of range (expected 1..=4)")]
    HeadingLevelOutOfRange(u8),
    #[error("table at block index {0} has no rows")]
    EmptyTable(usize),
    #[error("table cell has invalid span (colspan={colspan}, rowspan={rowspan})")]
    InvalidTableSpan { colspan: u32, rowspan: u32 },
    #[error("math node has empty LaTeX payload")]
    EmptyMath,
}

/// Validates schema invariants across the entire document tree.
pub fn validate_document(doc: &Document) -> Result<(), Vec<ValidationError>> {
    let mut errors = Vec::new();
    if doc.r#type != "doc" {
        errors.push(ValidationError::InvalidRootType(doc.r#type.clone()));
    }
    for (idx, block) in doc.content.iter().enumerate() {
        validate_block(block, idx, &mut errors);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_block(block: &BlockNode, idx: usize, errors: &mut Vec<ValidationError>) {
    match block {
        BlockNode::Heading { level, content, .. } => {
            if !(1..=4).contains(level) {
                errors.push(ValidationError::HeadingLevelOutOfRange(*level));
            }
            validate_inlines(content, errors);
        }
        BlockNode::Paragraph { content, .. } => validate_inlines(content, errors),
        BlockNode::BulletList { items } | BlockNode::OrderedList { items, .. } => {
            for item in items {
                for (i, b) in item.content.iter().enumerate() {
                    validate_block(b, i, errors);
                }
            }
        }
        BlockNode::Blockquote { content } | BlockNode::Callout { content, .. } => {
            for (i, b) in content.iter().enumerate() {
                validate_block(b, i, errors);
            }
        }
        BlockNode::MathBlock { latex } => {
            if latex.trim().is_empty() {
                errors.push(ValidationError::EmptyMath);
            }
        }
        BlockNode::Table { rows, .. } => {
            if rows.is_empty() {
                errors.push(ValidationError::EmptyTable(idx));
            }
            for row in rows {
                for cell in &row.cells {
                    if cell.colspan == 0 || cell.rowspan == 0 {
                        errors.push(ValidationError::InvalidTableSpan {
                            colspan: cell.colspan,
                            rowspan: cell.rowspan,
                        });
                    }
                    validate_inlines(&cell.content, errors);
                }
            }
        }
        BlockNode::CodeBlock { .. } | BlockNode::Figure { .. } | BlockNode::PageBreak => {}
    }
}

fn validate_inlines(inlines: &[InlineNode], errors: &mut Vec<ValidationError>) {
    for node in inlines {
        if let InlineNode::MathInline { latex } = node {
            if latex.trim().is_empty() {
                errors.push(ValidationError::EmptyMath);
            }
        }
    }
}
