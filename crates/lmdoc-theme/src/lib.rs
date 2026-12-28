//! Unified ThemeSpec layer for LMDoc.
//!
//! A single `ThemeSpec` JSON drives both the frontend A4 ProseMirror CSS variables
//! and the backend DOCX/PDF exporters so on-screen editing and exported documents stay in sync.

pub mod css;
pub mod presets;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use css::to_css_variables;
pub use presets::{PresetId, builtin_presets, load_preset};

#[derive(Debug, Error)]
pub enum ThemeError {
    #[error("unknown theme preset '{0}' (available: academic, official, tech_report)")]
    UnknownPreset(String),
    #[error("invalid ThemeSpec JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

/// Complete document visual & typographic specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub paper: PaperSpec,
    pub fonts: DualFontSpec,
    pub body: BodyStyle,
    pub headings: [HeadingStyle; 4],
    pub table: TableStyle,
    pub code: CodeStyle,
    pub header_footer: HeaderFooterSpec,
}

impl ThemeSpec {
    pub fn from_json(json: &str) -> Result<Self, ThemeError> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn to_json_pretty(&self) -> Result<String, ThemeError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn to_css(&self) -> String {
        to_css_variables(self)
    }

    /// Available printable content width in millimeters.
    pub fn content_width_mm(&self) -> f64 {
        (self.paper.width_mm - self.paper.margin_left_mm - self.paper.margin_right_mm).max(20.0)
    }

    /// Available printable content height in millimeters.
    pub fn content_height_mm(&self) -> f64 {
        (self.paper.height_mm - self.paper.margin_top_mm - self.paper.margin_bottom_mm).max(20.0)
    }
}

/// Paper geometry in millimeters (default A4: 210 x 297 mm).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperSpec {
    pub name: String,
    pub width_mm: f64,
    pub height_mm: f64,
    pub margin_top_mm: f64,
    pub margin_bottom_mm: f64,
    pub margin_left_mm: f64,
    pub margin_right_mm: f64,
}

impl PaperSpec {
    pub fn a4(top: f64, bottom: f64, left: f64, right: f64) -> Self {
        Self {
            name: "A4".to_string(),
            width_mm: 210.0,
            height_mm: 297.0,
            margin_top_mm: top,
            margin_bottom_mm: bottom,
            margin_left_mm: left,
            margin_right_mm: right,
        }
    }

    /// Convert millimeters to OOXML twips (1 inch = 25.4 mm = 1440 twips).
    pub fn mm_to_twips(mm: f64) -> u32 {
        ((mm / 25.4) * 1440.0).round().max(0.0) as u32
    }
}

/// Dual Latin + CJK font bindings written explicitly to `w:ascii`/`w:hAnsi` and `w:eastAsia`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DualFontSpec {
    pub body_latin: String,
    pub body_cjk: String,
    pub heading_latin: String,
    pub heading_cjk: String,
    pub mono_latin: String,
    pub mono_cjk: String,
    pub math_font: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BodyStyle {
    pub font_size_pt: f64,
    pub line_height_multiple: f64,
    pub first_line_indent_chars: f64,
    pub space_after_pt: f64,
    pub text_color_hex: String,
    pub justify: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadingStyle {
    pub level: u8,
    pub font_size_pt: f64,
    pub bold: bool,
    pub space_before_pt: f64,
    pub space_after_pt: f64,
    pub color_hex: String,
    pub numbering_format: NumberingFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberingFormat {
    None,
    Decimal,       // 1, 1.1, 1.1.1
    ChineseSection, // 一、 / （一） / 1. / （1）
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableStyle {
    pub three_line_table: bool,
    pub header_fill_hex: Option<String>,
    pub border_color_hex: String,
    pub outer_border_pt: f64,
    pub inner_border_pt: f64,
    pub font_size_pt: f64,
    pub repeat_header: bool,
    pub prevent_row_split: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeStyle {
    pub font_size_pt: f64,
    pub background_hex: String,
    pub border_hex: String,
    /// Whether inline code spans (`...`) render with a shaded background pill/box.
    /// Defaults to `false` for formal academic/official typography (clean monospace only).
    #[serde(default)]
    pub inline_code_box: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeaderFooterSpec {
    pub show_header: bool,
    pub header_text: String,
    pub show_page_numbers: bool,
}
