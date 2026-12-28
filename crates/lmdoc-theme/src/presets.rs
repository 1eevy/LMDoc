use crate::{
    BodyStyle, CodeStyle, DualFontSpec, HeaderFooterSpec, HeadingStyle, NumberingFormat, PaperSpec,
    TableStyle, ThemeError, ThemeSpec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetId {
    Academic,
    Official,
    TechReport,
}

impl PresetId {
    pub fn parse(s: &str) -> Result<Self, ThemeError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "academic" | "paper" | "学术" => Ok(Self::Academic),
            "official" | "gov" | "公文" => Ok(Self::Official),
            "tech_report" | "tech" | "report" | "技术报告" => Ok(Self::TechReport),
            other => Err(ThemeError::UnknownPreset(other.to_string())),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Academic => "academic",
            Self::Official => "official",
            Self::TechReport => "tech_report",
        }
    }
}

pub fn builtin_presets() -> Vec<ThemeSpec> {
    vec![academic_preset(), official_preset(), tech_report_preset()]
}

pub fn load_preset(id: &str) -> Result<ThemeSpec, ThemeError> {
    match PresetId::parse(id)? {
        PresetId::Academic => Ok(academic_preset()),
        PresetId::Official => Ok(official_preset()),
        PresetId::TechReport => Ok(tech_report_preset()),
    }
}

/// 学术论文预设（宋体 + Times New Roman，三线表，多级数字编号）
pub fn academic_preset() -> ThemeSpec {
    ThemeSpec {
        id: "academic".to_string(),
        name: "学术论文（国标三线表）".to_string(),
        description: "宋体/Times New Roman 双字体、1.5倍行距、三线表与多级学术编号".to_string(),
        paper: PaperSpec::a4(25.4, 25.4, 31.7, 31.7),
        fonts: DualFontSpec {
            body_latin: "Times New Roman".to_string(),
            body_cjk: "SimSun".to_string(),
            heading_latin: "Times New Roman".to_string(),
            heading_cjk: "SimHei".to_string(),
            mono_latin: "Consolas".to_string(),
            mono_cjk: "SimSun".to_string(),
            math_font: "Cambria Math".to_string(),
        },
        body: BodyStyle {
            font_size_pt: 10.5, // 五号
            line_height_multiple: 1.5,
            first_line_indent_chars: 2.0,
            space_after_pt: 4.0,
            text_color_hex: "1A1A1A".to_string(),
            justify: true,
        },
        headings: [
            HeadingStyle {
                level: 1,
                font_size_pt: 15.0, // 小三
                bold: true,
                space_before_pt: 14.0,
                space_after_pt: 8.0,
                color_hex: "111111".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
            HeadingStyle {
                level: 2,
                font_size_pt: 14.0, // 四号
                bold: true,
                space_before_pt: 12.0,
                space_after_pt: 6.0,
                color_hex: "111111".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
            HeadingStyle {
                level: 3,
                font_size_pt: 12.0, // 小四
                bold: true,
                space_before_pt: 10.0,
                space_after_pt: 4.0,
                color_hex: "222222".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
            HeadingStyle {
                level: 4,
                font_size_pt: 10.5,
                bold: true,
                space_before_pt: 8.0,
                space_after_pt: 2.0,
                color_hex: "222222".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
        ],
        table: TableStyle {
            three_line_table: true,
            header_fill_hex: None,
            border_color_hex: "000000".to_string(),
            outer_border_pt: 1.5,
            inner_border_pt: 0.75,
            font_size_pt: 9.5,
            repeat_header: true,
            prevent_row_split: true,
        },
        code: CodeStyle {
            font_size_pt: 9.0,
            background_hex: "F6F8FA".to_string(),
            border_hex: "D0D7DE".to_string(),
            inline_code_box: false,
        },
        header_footer: HeaderFooterSpec {
            show_header: true,
            header_text: String::new(),
            show_page_numbers: true,
        },
    }
}

/// 中文公文预设（GB/T 9704-2012 党政机关公文格式参考）
pub fn official_preset() -> ThemeSpec {
    ThemeSpec {
        id: "official".to_string(),
        name: "标准公文（GB/T 9704）".to_string(),
        description: "仿宋三号正文、黑体/楷体分层标题、公文标准天头地脚边距".to_string(),
        paper: PaperSpec::a4(37.0, 35.0, 28.0, 26.0),
        fonts: DualFontSpec {
            body_latin: "Times New Roman".to_string(),
            body_cjk: "FangSong".to_string(),
            heading_latin: "Times New Roman".to_string(),
            heading_cjk: "SimHei".to_string(),
            mono_latin: "Courier New".to_string(),
            mono_cjk: "FangSong".to_string(),
            math_font: "Cambria Math".to_string(),
        },
        body: BodyStyle {
            font_size_pt: 16.0, // 三号
            line_height_multiple: 1.35,
            first_line_indent_chars: 2.0,
            space_after_pt: 0.0,
            text_color_hex: "000000".to_string(),
            justify: true,
        },
        headings: [
            HeadingStyle {
                level: 1,
                font_size_pt: 16.0,
                bold: false,
                space_before_pt: 10.0,
                space_after_pt: 4.0,
                color_hex: "000000".to_string(),
                numbering_format: NumberingFormat::ChineseSection,
            },
            HeadingStyle {
                level: 2,
                font_size_pt: 16.0,
                bold: false,
                space_before_pt: 8.0,
                space_after_pt: 4.0,
                color_hex: "000000".to_string(),
                numbering_format: NumberingFormat::ChineseSection,
            },
            HeadingStyle {
                level: 3,
                font_size_pt: 16.0,
                bold: true,
                space_before_pt: 6.0,
                space_after_pt: 2.0,
                color_hex: "000000".to_string(),
                numbering_format: NumberingFormat::ChineseSection,
            },
            HeadingStyle {
                level: 4,
                font_size_pt: 16.0,
                bold: false,
                space_before_pt: 4.0,
                space_after_pt: 2.0,
                color_hex: "000000".to_string(),
                numbering_format: NumberingFormat::ChineseSection,
            },
        ],
        table: TableStyle {
            three_line_table: false,
            header_fill_hex: Some("F2F2F2".to_string()),
            border_color_hex: "000000".to_string(),
            outer_border_pt: 1.0,
            inner_border_pt: 0.5,
            font_size_pt: 12.0,
            repeat_header: true,
            prevent_row_split: true,
        },
        code: CodeStyle {
            font_size_pt: 10.5,
            background_hex: "F5F5F5".to_string(),
            border_hex: "CCCCCC".to_string(),
            inline_code_box: false,
        },
        header_footer: HeaderFooterSpec {
            show_header: false,
            header_text: String::new(),
            show_page_numbers: true,
        },
    }
}

/// 现代技术报告预设（微软雅黑/思源黑体 + Inter + 网格表）
pub fn tech_report_preset() -> ThemeSpec {
    ThemeSpec {
        id: "tech_report".to_string(),
        name: "现代技术报告".to_string(),
        description: "无衬线清晰层级、蓝灰视觉点缀、适合研发方案与商业汇报".to_string(),
        paper: PaperSpec::a4(24.0, 24.0, 25.4, 25.4),
        fonts: DualFontSpec {
            body_latin: "Calibri".to_string(),
            body_cjk: "Microsoft YaHei".to_string(),
            heading_latin: "Calibri".to_string(),
            heading_cjk: "Microsoft YaHei".to_string(),
            mono_latin: "JetBrains Mono".to_string(),
            mono_cjk: "Microsoft YaHei".to_string(),
            math_font: "Cambria Math".to_string(),
        },
        body: BodyStyle {
            font_size_pt: 10.5,
            line_height_multiple: 1.45,
            first_line_indent_chars: 0.0,
            space_after_pt: 6.0,
            text_color_hex: "1F2937".to_string(),
            justify: false,
        },
        headings: [
            HeadingStyle {
                level: 1,
                font_size_pt: 18.0,
                bold: true,
                space_before_pt: 18.0,
                space_after_pt: 8.0,
                color_hex: "0F172A".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
            HeadingStyle {
                level: 2,
                font_size_pt: 14.0,
                bold: true,
                space_before_pt: 14.0,
                space_after_pt: 6.0,
                color_hex: "1E3A5F".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
            HeadingStyle {
                level: 3,
                font_size_pt: 12.0,
                bold: true,
                space_before_pt: 10.0,
                space_after_pt: 4.0,
                color_hex: "334155".to_string(),
                numbering_format: NumberingFormat::Decimal,
            },
            HeadingStyle {
                level: 4,
                font_size_pt: 10.5,
                bold: true,
                space_before_pt: 8.0,
                space_after_pt: 3.0,
                color_hex: "475569".to_string(),
                numbering_format: NumberingFormat::None,
            },
        ],
        table: TableStyle {
            three_line_table: false,
            header_fill_hex: Some("EEF2F6".to_string()),
            border_color_hex: "CBD5E1".to_string(),
            outer_border_pt: 1.0,
            inner_border_pt: 0.5,
            font_size_pt: 9.5,
            repeat_header: true,
            prevent_row_split: true,
        },
        code: CodeStyle {
            font_size_pt: 9.0,
            background_hex: "F8FAFC".to_string(),
            border_hex: "E2E8F0".to_string(),
            inline_code_box: true,
        },
        header_footer: HeaderFooterSpec {
            show_header: true,
            header_text: String::new(),
            show_page_numbers: true,
        },
    }
}
