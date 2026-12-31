//! Pure-Rust LaTeX to Word Native OMML (`m:oMath` / `m:oMathPara`) compiler.
//!
//! Converts scientific LaTeX expressions directly to native Word-editable
//! Office Math Markup Language, with explicit CJK font fallback for `\text{中文}`,
//! full TeX 2.09 (`\rm`, `\bf`, `\cal`, `\over`) and physics/chemistry macro support,
//! and lenient per-macro degradation so an unknown macro never destroys an entire equation.

pub mod emit;
pub mod lexer;
pub mod parser;
pub mod sanitize;

use thiserror::Error;

pub use sanitize::{
    repair_glued_latex_macros, sanitize_latex, unicode_subscript_to_text,
    unicode_superscript_to_text,
};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OmmlError {
    #[error("empty LaTeX expression")]
    EmptyExpression,
    #[error("unsupported LaTeX macro or environment: {0}")]
    UnsupportedMacro(String),
    #[error("malformed LaTeX syntax: {0}")]
    SyntaxError(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmmlOptions {
    /// Font used for math symbols (default: `Cambria Math`).
    pub math_font: String,
    /// East Asian fallback font used for CJK text inside `\text{...}` (default: `SimSun`).
    pub cjk_font: String,
    /// Wrap output in `<m:oMathPara>` for block display equations.
    pub display_mode: bool,
}

impl Default for OmmlOptions {
    fn default() -> Self {
        Self {
            math_font: "Cambria Math".to_string(),
            cjk_font: "SimSun".to_string(),
            display_mode: false,
        }
    }
}

/// Result of compiling LaTeX to OMML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OmmlResult {
    /// Native Word-editable OMML XML fragment (`<m:oMath>...</m:oMath>` or `<m:oMathPara>...</m:oMathPara>`).
    Native(String),
    /// Safe fallback when expression is empty or exceeds recursion/syntax safety limits.
    Fallback {
        latex: String,
        reason: String,
    },
}

/// Compiles a LaTeX math string into OMML using conservative sanitization + lenient macro
/// degradation, never panicking and preserving native Word math structure even on harsh PDF-OCR
/// or legacy TeX formulas.
pub fn compile_latex(latex: &str, opts: &OmmlOptions) -> OmmlResult {
    let trimmed = latex.trim();
    if trimmed.is_empty() {
        return OmmlResult::Fallback {
            latex: latex.to_string(),
            reason: OmmlError::EmptyExpression.to_string(),
        };
    }

    match compile_latex_lenient(trimmed, opts) {
        Ok(xml) => OmmlResult::Native(xml),
        Err(err) => OmmlResult::Fallback {
            latex: trimmed.to_string(),
            reason: err.to_string(),
        },
    }
}

/// Lenient compilation: runs conservative LaTeX sanitization (glued macros, fullwidth OCR ops,
/// unmatched `\left`/`\right`, prime double superscripts, legacy aliases) and gracefully degrades
/// unknown macros/environments to upright runs or unwrapped groups.
pub fn compile_latex_lenient(latex: &str, opts: &OmmlOptions) -> Result<String, OmmlError> {
    let repaired = sanitize::sanitize_latex(latex);
    let tokens = lexer::tokenize(&repaired)?;
    let nodes = parser::parse_lenient(&tokens)?;
    Ok(emit::emit_omml(&nodes, opts))
}

/// Strict compilation returning `Err` on unsupported macros or syntax errors.
pub fn compile_latex_strict(latex: &str, opts: &OmmlOptions) -> Result<String, OmmlError> {
    let tokens = lexer::tokenize(latex)?;
    let nodes = parser::parse(&tokens)?;
    Ok(emit::emit_omml(&nodes, opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_fraction_and_superscript() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };
        let res = compile_latex(r"E = \frac{1}{2} m v^2 + \sqrt{x_i}", &opts);
        match res {
            OmmlResult::Native(xml) => {
                assert!(xml.starts_with("<m:oMathPara>"));
                assert!(xml.contains("<m:f>"));
                assert!(xml.contains("<m:sSup>"));
                assert!(xml.contains("<m:rad>"));
                assert!(xml.contains("<m:sSub>"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }
    }

    #[test]
    fn compiles_cjk_text_with_east_asia_font() {
        let opts = OmmlOptions::default();
        let res = compile_latex(r"\eta = \frac{\text{输出功率}}{\text{输入功率}}", &opts);
        match res {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("η"));
                assert!(xml.contains("w:eastAsia=\"SimSun\""));
                assert!(xml.contains("输出功率"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }
    }

    #[test]
    fn compiles_sum_and_matrix() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };
        let res = compile_latex(
            r"\sum_{i=1}^{n} x_i = \begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            &opts,
        );
        match res {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:nary>"));
                assert!(xml.contains("<m:m>"));
                assert!(xml.contains(r#"<m:count m:val="2"/>"#));
                assert!(!xml.contains("<m:e></m:e></m:nary>"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }
    }

    #[test]
    fn compiles_boxed_underbrace_cases_and_advanced_llm_symbols() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };
        let boxed = compile_latex(
            r"\boxed{\mathcal{L}(\theta) \triangleq \underbrace{\mathbb{E}_{x \sim \mathcal{D}}[\ell(x)]}_{\text{期望损失}}}",
            &opts,
        );
        match boxed {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:borderBox>"));
                assert!(xml.contains("<m:groupChr>"));
                assert!(xml.contains("≜"));
                assert!(xml.contains("ℒ"));
                assert!(xml.contains("𝔼"));
                assert!(xml.contains("𝒟"));
                assert!(xml.contains("期望损失"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }

        let cases = compile_latex(
            r"f(x) = \begin{cases} 1, & x \geq 0 \\ 0, & x < 0 \end{cases}",
            &opts,
        );
        match cases {
            OmmlResult::Native(xml) => {
                assert!(xml.contains(r#"<m:mcJc m:val="left"/>"#));
                assert!(xml.contains(r#"<m:begChr m:val="{"/>"#));
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }
    }

    #[test]
    fn adversarial_deep_nesting_and_xml_control_chars_degrade_safely() {
        let opts = OmmlOptions::default();
        // 1. Deeply nested braces (> 64 levels) must fall back cleanly instead of stack overflow
        let deep = format!("{}x{}", "{".repeat(120), "}".repeat(120));
        assert!(matches!(compile_latex(&deep, &opts), OmmlResult::Fallback { .. }));

        // 2. Illegal XML 1.0 control characters must be stripped from emitted OMML
        let with_ctrl = "x + \u{0000}\u{0007}\u{001F}y";
        if let OmmlResult::Native(xml) = compile_latex(with_ctrl, &opts) {
            assert!(!xml.contains('\u{0000}'));
            assert!(!xml.contains('\u{0007}'));
            assert!(!xml.contains('\u{001F}'));
        }
    }

    #[test]
    fn inline_flat_delimiters_emit_plain_runs_for_wps_compat_while_tall_use_grow() {
        let inline_opts = OmmlOptions {
            display_mode: false,
            ..Default::default()
        };
        let norm = compile_latex(r"\left\| m_i \right\| - 1", &inline_opts);
        match norm {
            OmmlResult::Native(xml) => {
                assert!(!xml.contains("<m:d>"), "flat inline norm should avoid <m:d>: {xml}");
                assert!(xml.contains("‖"), "norm symbol should be preserved: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }

        let tall = compile_latex(r"\left( \frac{a}{b} \right)", &inline_opts);
        match tall {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:d>"), "tall delimiter should use <m:d>: {xml}");
                assert!(xml.contains(r#"<m:grow m:val="1"/>"#));
                assert!(xml.contains("<m:ctrlPr>"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("unexpected fallback: {reason}"),
        }
    }

    #[test]
    fn compiles_gather_multline_rcases_starred_matrix_and_argmax() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };
        let gather = compile_latex(r"\begin{gather*} a = 1 \\ b = 2 \end{gather*}", &opts);
        match gather {
            OmmlResult::Native(xml) => {
                assert_eq!(xml.matches("<m:mr>").count(), 2, "gather* must keep both rows: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("gather* fallback: {reason}"),
        }

        let starred = compile_latex(
            r"\argmax_{\theta} \begin{pmatrix*}[r] -1 & 2 \\ 3 & -4 \end{pmatrix*}",
            &opts,
        );
        match starred {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:limLow>"), "argmax should lower-limit subscript: {xml}");
                assert!(xml.contains("arg max"));
                assert!(xml.contains("<m:m>"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("starred matrix fallback: {reason}"),
        }

        let rcases = compile_latex(r"\begin{rcases} x = 1 \\ y = 2 \end{rcases} \implies z = 3", &opts);
        match rcases {
            OmmlResult::Native(xml) => {
                assert!(xml.contains(r#"<m:endChr m:val="}"/>"#));
                assert!(xml.contains("⇒"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("rcases fallback: {reason}"),
        }
    }

    #[test]
    fn compiles_extended_envs_nicefrac_smash_negations_and_arrows() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };
        let flalign = compile_latex(r"\begin{flalign*} x &= 1 \\ y &= 2 \end{flalign*}", &opts);
        assert!(matches!(flalign, OmmlResult::Native(ref xml) if xml.matches("<m:mr>").count() == 2));

        let alignat = compile_latex(r"\begin{alignat*}{2} a &= 1 & b &= 2 \end{alignat*}", &opts);
        assert!(matches!(alignat, OmmlResult::Native(ref xml) if xml.contains("<m:m>")));

        let expr = compile_latex(
            r"\nicefrac{1}{2} + f'(x)~\smash{g(x)} \not\subseteq \xRightarrow{\text{推导}} \fbox{y}",
            &opts,
        );
        match expr {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:f>"), "nicefrac should emit fraction: {xml}");
                assert!(xml.contains("′"), "prime should emit Unicode prime: {xml}");
                assert!(xml.contains("⊈"), "not subseteq should emit ⊈: {xml}");
                assert!(xml.contains("<m:limUpp>"), "xRightarrow should emit upper limit: {xml}");
                assert!(xml.contains("<m:borderBox>"), "fbox should emit borderBox: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("extended expr fallback: {reason}"),
        }
    }

    #[test]
    fn compiles_deepseek_tex209_rm_bf_cal_infix_over_and_physics_chemistry() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };
        // Exact DeepSeek physics formula reported by user
        let deepseek_eq = r"J_{\rm eff}=\frac{2A_{\rm GB}}{t_{\rm GB}}";
        assert!(compile_latex_strict(deepseek_eq, &opts).is_ok());
        match compile_latex(deepseek_eq, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:f>"), "must emit native fraction: {xml}");
                assert!(xml.contains("<m:sSub>"), "must emit native subscript: {xml}");
                assert!(xml.contains(r#"<m:nor/>"#), r"\rm subscript must be upright: {xml}");
                assert!(!xml.contains(r"\rm"), "raw \\rm must not leak into OMML: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("DeepSeek eq fell back: {reason}"),
        }

        // Scoped \bf and \cal + TeX infix \over and \choose
        let tex209 = r"{\cal H}_{\rm eff} = -{\bf M} \cdot {\bf H}_{\rm ext} + {a + b \over c} + {n \choose k}";
        match compile_latex(tex209, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("ℋ"), "scoped \\cal H should emit ℋ: {xml}");
                assert!(xml.contains(r#"<m:sty m:val="b"/>"#), "scoped \\bf should emit bold: {xml}");
                assert!(xml.contains("<m:f>"), "infix \\over should emit fraction: {xml}");
                assert!(xml.contains("<m:d>"), "infix \\choose should emit binom delim: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("tex209 fell back: {reason}"),
        }

        // Chemistry \ce, physics \dv/\pdv/\dd, AMS \lesssim/\AA, multiline \substack
        let sci = r"\ce{Nd2Fe14B}: \dv{M}{t} = -\gamma M \times H_{\rm eff}, \quad \sum_{\substack{i=1 \\ i \neq j}} \frac{1}{r_{ij}} \lesssim 10\,\AA";
        match compile_latex(sci, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:f>"));
                assert!(xml.contains("≲"));
                assert!(xml.contains("Å"));
                assert!(xml.contains("<m:nary>"));
            }
            OmmlResult::Fallback { reason, .. } => panic!("sci expr fell back: {reason}"),
        }
    }

    #[test]
    fn lenient_mode_degrades_unknown_macro_without_destroying_equation() {
        let opts = OmmlOptions::default();
        let exotic = r"E = \frac{\mycustomwrap{A_1}}{2} + \myunknownop";
        // Strict mode still catches unknown macros
        assert!(compile_latex_strict(exotic, &opts).is_err());
        // Default compile_latex stays native OMML and preserves the fraction & content
        match compile_latex(exotic, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:f>"), "fraction must survive unknown macro: {xml}");
                assert!(xml.contains("<m:sSub>"), "inner subscript must survive unwrap: {xml}");
                assert!(xml.contains("myunknownop"), "unknown bare macro renders upright: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => {
                panic!("lenient compile_latex should not fall back on unknown macro: {reason}")
            }
        }
    }

    #[test]
    fn repairs_glued_latex_macros_such_as_mathbf_delta_h() {
        assert_eq!(
            repair_glued_latex_macros(r"\mathbf{\deltaH}"),
            r"\mathbf{\delta H}"
        );
        assert_eq!(
            repair_glued_latex_macros(r"\mathbf{\deltaH_i} + \DeltaE + \partialt + {\bfM} + \vecM"),
            r"\mathbf{\delta H_i} + \Delta E + \partial t + {\bf M} + \vec{M}"
        );
        // Valid commands must never be split
        assert_eq!(
            repair_glued_latex_macros(r"\varepsilon + \vartheta + \rightarrow + \operatorname{Re}"),
            r"\varepsilon + \vartheta + \rightarrow + \operatorname{Re}"
        );

        let opts = OmmlOptions::default();
        match compile_latex(r"\mathbf{\deltaH}", &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("δ"), "must emit Greek delta δ: {xml}");
                assert!(xml.contains(">H<"), "must emit H: {xml}");
                assert!(xml.contains(r#"<m:sty m:val="b"/>"#), "must stay bold: {xml}");
                assert!(!xml.contains("deltaH"), "must not leak literal deltaH: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => {
                panic!("\\mathbf{{\\deltaH}} fell back: {reason}")
            }
        }
    }

    #[test]
    fn compiles_harsh_pdf_ocr_and_legacy_latex_end_to_end() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };

        let ocr_eq = r"\mathfrak{g} \mkern-3mu f'^2 ＝ \widebar{x} + \text{\textbf{粗体}} + \operatornamewithlimits{arg\,max}_i";
        match compile_latex(ocr_eq, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("𝔤"), "must map \\mathfrak{{g}} to 𝔤: {xml}");
                assert!(!xml.contains("3mu"), "must skip \\mkern dimension: {xml}");
                assert!(xml.contains("′"), "must keep prime: {xml}");
                assert!(xml.contains("<m:sSup>"), "must keep ^2 superscript: {xml}");
                assert!(xml.contains("="), "must normalize fullwidth OCR ＝: {xml}");
                assert!(xml.contains("<m:bar>"), "must compile \\widebar: {xml}");
                assert!(xml.contains("粗体"), "must keep nested text: {xml}");
                assert!(!xml.contains("textbf"), "must unwrap nested \\textbf: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("OCR eq fell back: {reason}"),
        }

        let arr_eq = r"\begin{array}{cc} \hline a & b \\ \multicolumn{2}{c}{c} \end{array} + \left( x \\ + y \right)";
        match compile_latex(arr_eq, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains("<m:m>"), "array must emit matrix: {xml}");
                assert!(!xml.contains("hline"), "hline must not leak: {xml}");
                assert!(!xml.contains("multicolumn"), "multicolumn must not leak: {xml}");
                assert!(xml.contains(">c<"), "multicolumn content must be preserved: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("array eq fell back: {reason}"),
        }
    }

    #[test]
    fn compiles_siunitx_double_scripts_text_inline_math_comments_and_mathtools() {
        let opts = OmmlOptions {
            display_mode: true,
            ..Default::default()
        };

        // siunitx + Unicode superscripts + double subscript/superscript + inline $ inside \text
        let complex = concat!(
            r"\SI{1.2}{\tesla} + \qty{300}{\kelvin} + \ang{90} + x_a_b + f_i'^2 + 10⁻¹ \text{for $x > 0$}",
            "\n",
            r"% inline TeX comment that must be stripped",
            "\n",
            r"+ \llbracket v \rrbracket \coloneq \prescript{238}{92}{\text{U}} + \sideset{_a^b}{_c^d}\sum_i x_i"
        );
        match compile_latex(complex, &opts) {
            OmmlResult::Native(xml) => {
                assert!(xml.contains(">T<"), "siunitx \\tesla must emit T: {xml}");
                assert!(xml.contains(">K<"), "siunitx \\kelvin must emit K: {xml}");
                assert!(xml.contains("°"), "siunitx \\ang must emit °: {xml}");
                assert!(xml.contains("⟦"), "\\llbracket must emit ⟦: {xml}");
                assert!(xml.contains("⟧"), "\\rrbracket must emit ⟧: {xml}");
                assert!(xml.contains("≔"), "\\coloneq must emit ≔: {xml}");
                assert!(!xml.contains("comment"), "TeX % comment must be stripped: {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("complex academic eq fell back: {reason}"),
        }

        // AMS `\\*` no-pagebreak row break and `tabular` inside math
        let tabular = r"\begin{tabular}{cc} a & b \\* c & d \end{tabular}";
        match compile_latex(tabular, &opts) {
            OmmlResult::Native(xml) => {
                assert_eq!(xml.matches("<m:mr>").count(), 2, "tabular should emit 2 rows: {xml}");
                assert!(!xml.contains('*'), "\\\\* must not leak '*': {xml}");
            }
            OmmlResult::Fallback { reason, .. } => panic!("tabular eq fell back: {reason}"),
        }
    }
}
