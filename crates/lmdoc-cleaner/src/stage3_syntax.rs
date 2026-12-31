use crate::stage2_noise::{is_fence_closer, parse_fence_opener};
use crate::CleanStats;
use regex::Regex;
use std::sync::OnceLock;

/// Top-level LaTeX math environments that LLMs frequently emit bare (without `$$...$$`).
const BARE_MATH_ENVS: &[&str] = &[
    "equation",
    "equation*",
    "displaymath",
    "align",
    "align*",
    "aligned",
    "flalign",
    "flalign*",
    "alignat",
    "alignat*",
    "gather",
    "gather*",
    "gathered",
    "multline",
    "multline*",
    "subequations",
    "cases",
    "dcases",
    "rcases",
    "drcases",
    "split",
    "eqnarray",
    "eqnarray*",
    "pmatrix",
    "pmatrix*",
    "bmatrix",
    "bmatrix*",
    "Bmatrix",
    "Bmatrix*",
    "vmatrix",
    "vmatrix*",
    "Vmatrix",
    "Vmatrix*",
    "matrix",
    "matrix*",
    "smallmatrix",
    "array",
    "alignedat",
    "alignedat*",
    "dmath",
    "dmath*",
    "empheq",
    "numcases",
    "subnumcases",
];

/// Stage 3: Syntax pre-repair for Chinese punctuation, LaTeX math dialects, and all Markdown table variants.
///
/// Key first-principles invariants:
/// 1. **Inline-code inviolability**: `\[...\]`, `\(...\)`, and CJK bold repair NEVER touch inside `` `...` `` (including multi-backtick spans).
/// 2. **Bounded display-math look-ahead**: an unclosed `$$`, `\[`, or `\begin{align}` NEVER swallows the rest of the document.
/// 3. **Currency-safe table splitting & lossless re-escaping**: bare `$100` in table cells never swallows subsequent columns, and `\|` is re-escaped after padding.
pub fn repair_syntax(input: &str, stats: &mut CleanStats) -> String {
    let mut output_lines: Vec<String> = Vec::new();
    let mut active_fence: Option<(u8, usize)> = None;
    let mut in_display_math = false;
    let lines: Vec<&str> = input.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if let Some((fc, flen)) = active_fence {
            if is_fence_closer(trimmed, fc, flen) {
                active_fence = None;
            }
            output_lines.push(line.to_string());
            i += 1;
            continue;
        } else if let Some(fence) = parse_fence_opener(trimmed) {
            active_fence = Some(fence);
            output_lines.push(line.to_string());
            i += 1;
            continue;
        }

        // Track multi-line $$...$$ or \[...\] / \\[...\\] display math blocks verbatim (with closing look-ahead,
        // including content on the opening/closing line like `$$ \begin{aligned} ... \end{aligned} $$`).
        let trimmed_no_punct = trimmed.trim_end_matches(['。', '.', ',', '，', ';', '；']);
        if in_display_math {
            if trimmed_no_punct == "$$" || trimmed_no_punct == r"\]" || trimmed_no_punct == r"\\]" {
                in_display_math = false;
                output_lines.push("$$".to_string());
            } else if let Some(prefix) = trimmed_no_punct
                .strip_suffix("$$")
                .or_else(|| trimmed_no_punct.strip_suffix(r"\\]"))
                .or_else(|| trimmed_no_punct.strip_suffix(r"\]"))
            {
                let body = prefix.trim_end();
                if !body.is_empty() {
                    output_lines.push(body.to_string());
                }
                in_display_math = false;
                output_lines.push("$$".to_string());
            } else {
                output_lines.push(line.to_string());
            }
            i += 1;
            continue;
        }

        if trimmed_no_punct == "$$"
            && trimmed == "$$"
            && has_closing_delimiter_ahead(&lines[i + 1..], "$$")
        {
            in_display_math = true;
            output_lines.push("$$".to_string());
            i += 1;
            continue;
        }

        // Multi-line `$$ <expr>` where closing `$$` is on a later line
        if let Some(after_open) = trimmed.strip_prefix("$$") {
            if !trimmed_no_punct.ends_with("$$")
                && !after_open.trim().is_empty()
                && has_closing_delimiter_ahead(&lines[i + 1..], "$$")
            {
                in_display_math = true;
                output_lines.push("$$".to_string());
                output_lines.push(after_open.trim().to_string());
                i += 1;
                continue;
            }
        }

        // Normalize standalone `\\[` or `\[` display math opener ONLY if a matching closer exists ahead
        if let Some((after_open, closer)) = trimmed
            .strip_prefix(r"\\[")
            .map(|rest| (rest, r"\\]"))
            .or_else(|| trimmed.strip_prefix(r"\[").map(|rest| (rest, r"\]")))
        {
            if !trimmed_no_punct.ends_with(closer)
                && has_closing_delimiter_ahead(&lines[i + 1..], closer)
            {
                stats.normalized_math_delimiters += 1;
                in_display_math = true;
                output_lines.push("$$".to_string());
                let first_body = after_open.trim();
                if !first_body.is_empty() {
                    output_lines.push(first_body.to_string());
                }
                i += 1;
                continue;
            }
        }

        // Multi-line stripped-backslash `[` ... `]` block emitted by Gemini App / ChatGPT App
        // ONLY when the enclosed body contains strong LaTeX commands.
        if trimmed == "[" {
            if let Some(close_rel) = find_bare_bracket_math_closer(&lines[i + 1..]) {
                stats.normalized_math_delimiters += 1;
                output_lines.push("$$".to_string());
                for body_line in &lines[i + 1..i + 1 + close_rel] {
                    output_lines.push((*body_line).to_string());
                }
                output_lines.push("$$".to_string());
                i += close_rel + 2;
                continue;
            }
        }

        // Normalize bare top-level \begin{align*}...\end{align*} ONLY if \end{env} exists ahead
        if let Some(env_name) = detect_bare_math_env_start(trimmed) {
            let end_marker = format!("\\end{{{env_name}}}");
            if lines[i..].iter().any(|l| l.contains(&end_marker)) {
                stats.normalized_math_delimiters += 1;
                output_lines.push("$$".to_string());
                while i < lines.len() {
                    output_lines.push(lines[i].to_string());
                    let hit_end = lines[i].contains(&end_marker);
                    i += 1;
                    if hit_end {
                        break;
                    }
                }
                output_lines.push("$$".to_string());
                continue;
            }
        }

        // Detect Markdown table block (standard, borderless, OR fullwidth-pipe `｜`) and pad columns uniformly
        let is_fw_table = i + 1 < lines.len()
            && trimmed.contains('｜')
            && lines[i + 1].trim().contains('｜')
            && is_md_table_candidate_row(&normalize_fullwidth_table_pipes(trimmed))
            && is_md_table_separator(&normalize_fullwidth_table_pipes(lines[i + 1].trim()));
        if is_fw_table
            || (i + 1 < lines.len()
                && is_md_table_candidate_row(trimmed)
                && is_md_table_separator(lines[i + 1].trim()))
        {
            let mut table_lines = Vec::new();
            let first_row = if is_fw_table {
                normalize_fullwidth_table_pipes(lines[i])
            } else {
                lines[i].to_string()
            };
            let sep_row = if is_fw_table {
                normalize_fullwidth_table_pipes(lines[i + 1].trim())
            } else {
                lines[i + 1].trim().to_string()
            };
            table_lines.push(normalize_line_math_and_bold(&first_row, stats));
            table_lines.push(sep_row);
            i += 2;
            while i < lines.len() {
                let t = lines[i].trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with("```") {
                    break;
                }
                let candidate = if is_fw_table && t.contains('｜') {
                    normalize_fullwidth_table_pipes(lines[i])
                } else {
                    lines[i].to_string()
                };
                if !is_md_table_candidate_row(candidate.trim()) {
                    break;
                }
                table_lines.push(normalize_line_math_and_bold(&candidate, stats));
                i += 1;
            }
            output_lines.extend(repair_md_table_block(&table_lines));
            continue;
        }

        // Single-line \\[ ... \\] or \[ ... \] (including optional trailing punctuation like `\[ E = mc^2 \]。`)
        if let Some(inner) = trimmed_no_punct
            .strip_prefix(r"\\[")
            .and_then(|s| s.strip_suffix(r"\\]"))
            .or_else(|| trimmed_no_punct.strip_prefix(r"\[").and_then(|s| s.strip_suffix(r"\]")))
        {
            let inner = inner.trim();
            if looks_like_math_content(inner) {
                stats.normalized_math_delimiters += 1;
                output_lines.push(format!("$${inner}$$"));
                i += 1;
                continue;
            }
        }

        // Single-line stripped-backslash `[ \LaTeX ]` from Gemini App / ChatGPT App
        if let Some(inner) = trimmed_no_punct
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        {
            let inner = inner.trim();
            if !inner.contains("](")
                && has_strong_latex_command(inner)
                && !contains_cjk_outside_text(inner)
            {
                stats.normalized_math_delimiters += 1;
                output_lines.push(format!("$${inner}$$"));
                i += 1;
                continue;
            }
        }

        // Bare standalone LaTeX display equation line (when mobile/desktop app strips `$$`/`\[...\]` completely)
        if looks_like_bare_standalone_latex_line(trimmed_no_punct) {
            stats.normalized_math_delimiters += 1;
            output_lines.push("$$".to_string());
            output_lines.push(trimmed_no_punct.to_string());
            output_lines.push("$$".to_string());
            i += 1;
            continue;
        }

        let heading_fixed = normalize_missing_cjk_heading_space(line);
        output_lines.push(normalize_line_math_and_bold(&heading_fixed, stats));
        i += 1;
    }

    output_lines.join("\n")
}

fn has_closing_delimiter_ahead(following: &[&str], closer: &str) -> bool {
    for l in following {
        let t = l.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            return false;
        }
        let no_punct = t.trim_end_matches(['。', '.', ',', '，', ';', '；']);
        if no_punct == closer || no_punct.ends_with(closer) {
            return true;
        }
    }
    false
}

fn detect_bare_math_env_start(trimmed: &str) -> Option<&'static str> {
    let rest = trimmed.strip_prefix(r"\begin{")?;
    let end_brace = rest.find('}')?;
    let env = &rest[..end_brace];
    BARE_MATH_ENVS.iter().copied().find(|&e| e == env)
}

/// Repairs LLM ATX headings missing a space after `##`..`######` before a CJK character or
/// explicit section number (e.g. `##核心结论`, `##1. 实验`, `###2.1 方法`), while never
/// touching single-hash `#标签`, `#123`, or `#define`.
fn normalize_missing_cjk_heading_space(line: &str) -> String {
    let leading_ws = line.len() - line.trim_start_matches(' ').len();
    if leading_ws > 3 {
        return line.to_string();
    }
    let rest = &line[leading_ws..];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if !(2..=6).contains(&hashes) {
        return line.to_string();
    }
    let after = &rest[hashes..];
    let Some(first) = after.chars().next() else {
        return line.to_string();
    };
    if first.is_whitespace() || first == '#' {
        return line.to_string();
    }
    let is_cjk = (0x4E00..=0x9FFF).contains(&(first as u32))
        || matches!(first, '（' | '【' | '《' | '「' | '『' | '“');
    let is_section_num = first.is_ascii_digit() && {
        let digits = after.bytes().take_while(|b| b.is_ascii_digit()).count();
        let tail = &after[digits..];
        tail.starts_with('.') || tail.starts_with('、') || tail.starts_with(')') || tail.starts_with('）')
    };
    if is_cjk || is_section_num {
        format!("{}{} {}", &line[..leading_ws], &rest[..hashes], after)
    } else {
        line.to_string()
    }
}

/// Applies LaTeX delimiter normalization and CJK bold repair ONLY outside inline code spans (`` `...` `` or `` ``...`` ``).
fn normalize_line_math_and_bold(line: &str, stats: &mut CleanStats) -> String {
    if !line.contains('`') {
        return normalize_plain_segment(line, stats);
    }

    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(tick) = rest.find('`') {
        out.push_str(&normalize_plain_segment(&rest[..tick], stats));
        let tick_len = rest[tick..].bytes().take_while(|&b| b == b'`').count();
        let delim = &rest[tick..tick + tick_len];
        let after_open = &rest[tick + tick_len..];
        if let Some(close) = after_open.find(delim) {
            out.push_str(delim);
            out.push_str(&after_open[..close + tick_len]);
            rest = &after_open[close + tick_len..];
        } else {
            out.push_str(&rest[tick..]);
            return out;
        }
    }
    out.push_str(&normalize_plain_segment(rest, stats));
    out
}

/// Rejects escaped Markdown brackets/parens around pure CJK labels like `\[确定\]` or `\(见下文\)`.
fn looks_like_math_content(inner: &str) -> bool {
    let t = inner.trim();
    if t.is_empty() {
        return false;
    }
    let has_math_signal = t.contains('\\')
        || t.contains('=')
        || t.contains('^')
        || t.contains('_')
        || t.contains('+')
        || t.contains('-')
        || t.contains('*')
        || t.contains('/')
        || t.contains('<')
        || t.contains('>')
        || t.contains('{')
        || t.contains('}');
    if has_math_signal {
        return true;
    }
    let has_cjk = t.chars().any(|c| (0x4E00..=0x9FFF).contains(&(c as u32)));
    !has_cjk
}

fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| (0x4E00..=0x9FFF).contains(&(c as u32)))
}

/// Returns true if `s` contains CJK characters OUTSIDE LaTeX `\text{...}` / `\mathrm{...}` / `\operatorname{...}`.
fn contains_cjk_outside_text(s: &str) -> bool {
    if !contains_cjk(s) {
        return false;
    }
    if !s.contains(r"\text") && !s.contains(r"\mathrm") && !s.contains(r"\operatorname") {
        return true;
    }
    static TEXT_GRP_RE: OnceLock<Regex> = OnceLock::new();
    let re = TEXT_GRP_RE
        .get_or_init(|| Regex::new(r"\\(?:text|textrm|textbf|mathrm|operatorname)\{[^}]*\}").unwrap());
    let stripped = re.replace_all(s, "");
    contains_cjk(&stripped)
}

/// Returns true when `s` contains a high-confidence LaTeX math command (never plain prose or Windows paths).
fn has_strong_latex_command(s: &str) -> bool {
    if !s.contains('\\') {
        return false;
    }
    static LATEX_CMD_RE: OnceLock<Regex> = OnceLock::new();
    let re = LATEX_CMD_RE.get_or_init(|| {
        Regex::new(
            r"\\(?:frac|dfrac|tfrac|cfrac|sqrt|sum|prod|int|iint|iiint|oint|lim|limsup|liminf|partial|nabla|infty|cdot|cdots|ldots|dots|times|div|pm|mp|le|leq|ge|geq|ne|neq|approx|equiv|sim|simeq|cong|propto|to|rightarrow|leftarrow|Rightarrow|Leftarrow|leftrightarrow|Leftrightarrow|mapsto|in|notin|subset|subseteq|supset|supseteq|cup|cap|forall|exists|neg|land|lor|vec|hat|bar|tilde|dot|ddot|overline|underline|widehat|widetilde|mathbf|mathrm|mathbb|mathcal|mathfrak|boldsymbol|bm|text|operatorname|left|right|big|Big|bigg|Bigg|sin|cos|tan|cot|sec|csc|arcsin|arccos|arctan|sinh|cosh|tanh|exp|ln|log|det|dim|ker|arg|max|min|sup|inf|alpha|beta|gamma|delta|epsilon|varepsilon|zeta|eta|theta|vartheta|iota|kappa|lambda|mu|nu|xi|pi|varpi|rho|varrho|sigma|varsigma|tau|upsilon|phi|varphi|chi|psi|omega|Gamma|Delta|Theta|Lambda|Xi|Pi|Sigma|Upsilon|Phi|Psi|Omega|begin|end|binom|choose|quad|qquad)\b",
        )
        .unwrap()
    });
    re.is_match(s)
}

/// Scans ahead for a matching bare `]` closing line for a stripped-backslash `[` display math block.
fn find_bare_bracket_math_closer(following: &[&str]) -> Option<usize> {
    let mut has_latex = false;
    for (idx, line) in following.iter().enumerate().take(40) {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") || t.starts_with('#') {
            return None;
        }
        let no_punct = t.trim_end_matches(['。', '.', ',', '，', ';', '；']);
        if no_punct == "]" {
            return if has_latex { Some(idx) } else { None };
        }
        if has_strong_latex_command(t) {
            has_latex = true;
        }
    }
    None
}

/// Detects bare standalone display-LaTeX lines whose outer `$$` / `\[...\]` were stripped by
/// native mobile/desktop LLM apps (e.g. `\frac{\partial u}{\partial t} = \alpha \nabla^2 u`
/// or `E_{\text{总}} = \frac{1}{2} m v^2`).
fn looks_like_bare_standalone_latex_line(trimmed: &str) -> bool {
    if trimmed.len() < 4
        || contains_cjk_outside_text(trimmed)
        || trimmed.contains('$')
        || trimmed.contains('`')
        || trimmed.contains("http://")
        || trimmed.contains("https://")
        || trimmed.starts_with(['#', '>', '|', '-', '*', '+', '!'])
    {
        return false;
    }
    // Reject Windows paths like `C:\Users\...` or UNC paths `\\server\share`
    if trimmed.starts_with(r"\\")
        || (trimmed.len() >= 3
            && trimmed.as_bytes()[0].is_ascii_alphabetic()
            && trimmed.as_bytes()[1] == b':'
            && trimmed.as_bytes()[2] == b'\\')
    {
        return false;
    }
    // Must contain a strong LaTeX math command AND either a math operator/structure or start with `\`
    if !has_strong_latex_command(trimmed) {
        return false;
    }
    let has_math_structure = trimmed.contains('=')
        || trimmed.contains('^')
        || trimmed.contains('_')
        || trimmed.contains('{')
        || trimmed.starts_with('\\');
    if !has_math_structure {
        return false;
    }
    // Reject prose sentences containing multiple long plain English words (e.g. `Use \alpha to scale the output`)
    let prose_words = trimmed
        .split_whitespace()
        .filter(|w| w.len() >= 4 && w.bytes().all(|b| b.is_ascii_alphabetic()))
        .count();
    prose_words <= 2
}

/// Returns true if `byte_pos` lies strictly inside an unescaped `$...$` or `$$...$$` math span in `s`.
fn is_inside_dollar_math(s: &str, byte_pos: usize) -> bool {
    let bytes = s.as_bytes();
    let limit = byte_pos.min(bytes.len());
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    while i < limit {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'$' {
            if !in_single && i + 1 < bytes.len() && bytes[i + 1] == b'$' {
                in_double = !in_double;
                i += 2;
                continue;
            }
            if !in_double {
                in_single = !in_single;
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    in_single || in_double
}

fn normalize_plain_segment(seg: &str, stats: &mut CleanStats) -> String {
    // Fast path: skip all 8 regexes and intermediate String allocations on clean prose lines
    let has_bs = seg.contains('\\');
    let has_bold = seg.contains("**");
    if !has_bs && !has_bold {
        return seg.to_string();
    }

    static DOUBLE_ESC_DISPLAY_RE: OnceLock<Regex> = OnceLock::new();
    static DOUBLE_ESC_PAREN_RE: OnceLock<Regex> = OnceLock::new();
    static ESCAPED_DOLLAR_MATH_RE: OnceLock<Regex> = OnceLock::new();
    static INLINE_DISPLAY_RE: OnceLock<Regex> = OnceLock::new();
    static INLINE_PAREN_RE: OnceLock<Regex> = OnceLock::new();
    static ESCAPED_BOLD_RE: OnceLock<Regex> = OnceLock::new();

    let mut s = seg.to_string();

    if has_bs {
        // 1. Double-escaped \\[ ... \\] and \\( ... \\) from Gemini App / Qwen / Kimi / Notion
        if s.contains(r"\\[") {
            let dbl_display_re = DOUBLE_ESC_DISPLAY_RE.get_or_init(|| Regex::new(r"\\\\\[(.+?)\\\\\]").unwrap());
            s = dbl_display_re
                .replace_all(&s, |caps: &regex::Captures| {
                    let inner = caps[1].trim();
                    if !looks_like_math_content(inner) {
                        return caps[0].to_string();
                    }
                    stats.normalized_math_delimiters += 1;
                    format!("$${inner}$$")
                })
                .into_owned();
        }

        if s.contains(r"\\(") {
            let dbl_paren_re = DOUBLE_ESC_PAREN_RE.get_or_init(|| Regex::new(r"\\\\\((.+?)\\\\\)").unwrap());
            s = dbl_paren_re
                .replace_all(&s, |caps: &regex::Captures| {
                    let inner = caps[1].trim();
                    if !looks_like_math_content(inner) {
                        return caps[0].to_string();
                    }
                    stats.normalized_math_delimiters += 1;
                    format!("${inner}$")
                })
                .into_owned();
        }

        // 2. Single-line embedded \[ ... \] -> $$...$$ (guarded against escaped Markdown brackets like `\[确定\]`)
        if s.contains(r"\[") {
            let display_re = INLINE_DISPLAY_RE.get_or_init(|| Regex::new(r"\\\[(.+?)\\\]").unwrap());
            s = display_re
                .replace_all(&s, |caps: &regex::Captures| {
                    let inner = caps[1].trim();
                    if !looks_like_math_content(inner) {
                        return caps[0].to_string();
                    }
                    stats.normalized_math_delimiters += 1;
                    format!("$${inner}$$")
                })
                .into_owned();
        }

        // 3. \( ... \) -> $...$ (guarded against escaped CJK parentheticals like `\(见下文\)`)
        if s.contains(r"\(") {
            let paren_re = INLINE_PAREN_RE.get_or_init(|| Regex::new(r"\\\((.+?)\\\)").unwrap());
            s = paren_re
                .replace_all(&s, |caps: &regex::Captures| {
                    let inner = caps[1].trim();
                    if !looks_like_math_content(inner) {
                        return caps[0].to_string();
                    }
                    stats.normalized_math_delimiters += 1;
                    format!("${inner}$")
                })
                .into_owned();
        }

        // 4. Over-escaped \$ ... \$ -> $...$ ONLY when inner carries genuine math signal (never currency like `\$100`)
        if s.contains(r"\$") {
            let esc_dollar_re = ESCAPED_DOLLAR_MATH_RE
                .get_or_init(|| Regex::new(r"\\\$([^$\n]{1,120})\\\$").unwrap());
            s = esc_dollar_re
                .replace_all(&s, |caps: &regex::Captures| {
                    let inner = caps[1].trim();
                    let has_signal = inner.contains('\\')
                        || inner.contains('^')
                        || inner.contains('_')
                        || inner.contains('=');
                    if !has_signal || contains_cjk_outside_text(inner) {
                        return caps[0].to_string();
                    }
                    stats.normalized_math_delimiters += 1;
                    format!("${inner}$")
                })
                .into_owned();
        }

        // 5. Stripped-backslash inline `( \LaTeX )` emitted by Gemini App / ChatGPT App
        //    Uses balanced-paren scanning so nested parens like `( f(x) = \frac{\sin(x)}{x} )` recover cleanly.
        if s.contains('(') && s.contains('\\') {
            s = repair_bare_paren_latex(&s, stats);
        }

        // Unescape over-escaped `\*\*bold\*\*` outside code spans/blocks (common in Notion/Word/LLM exports)
        if s.contains(r"\*\*") {
            let escaped_bold_re = ESCAPED_BOLD_RE.get_or_init(|| {
                Regex::new(r"\\\*\\\*([^*\n]+?)\\\*\\\*").unwrap()
            });
            s = escaped_bold_re
                .replace_all(&s, |caps: &regex::Captures| {
                    let inner = &caps[1];
                    let trimmed = inner.trim();
                    if trimmed.is_empty()
                        || trimmed.starts_with(['*', '/'])
                        || trimmed.ends_with(['*', '/'])
                        || !trimmed.chars().any(|c| c.is_alphabetic() || (0x4E00..=0x9FFF).contains(&(c as u32)))
                    {
                        return caps[0].to_string();
                    }
                    stats.repaired_cjk_bolds += 1;
                    format!("**{trimmed}**")
                })
                .into_owned();
        }
    }

    if s.contains("**") {
        s = repair_paired_bold_boundaries(&s, stats);
    }

    s
}

/// Balanced-parenthesis scanner for stripped-backslash `( \LaTeX )` spans emitted by Gemini/ChatGPT apps.
/// Supports nested parentheses like `( f(x) = \frac{\sin(x)}{x} )` while strictly avoiding
/// `$...$` math, Markdown `[label](url)` links, escaped `\(`, and CJK prose outside `\text{...}`.
fn repair_bare_paren_latex(input: &str, stats: &mut CleanStats) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut last = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'(' && !is_inside_dollar_math(input, i) {
            let prev_byte = if i > 0 { Some(bytes[i - 1]) } else { None };
            if prev_byte != Some(b']') && prev_byte != Some(b'\\') {
                let mut depth = 1usize;
                let mut j = i + 1;
                let mut aborted = false;
                while j < bytes.len() && j - i <= 200 {
                    match bytes[j] {
                        b'$' | b'\n' => {
                            aborted = true;
                            break;
                        }
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if !aborted && depth == 0 && j > i + 2 {
                    let inner = input[i + 1..j].trim();
                    if !inner.is_empty()
                        && !contains_cjk_outside_text(inner)
                        && !inner.contains("http://")
                        && !inner.contains("https://")
                        && has_strong_latex_command(inner)
                    {
                        out.push_str(&input[last..i]);
                        stats.normalized_math_delimiters += 1;
                        out.push('$');
                        out.push_str(inner);
                        out.push('$');
                        i = j + 1;
                        last = i;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    if last == 0 {
        return input.to_string();
    }
    out.push_str(&input[last..]);
    out
}

/// Linear-time paired `**...**` boundary normalizer.
///
/// Pairs opening and closing `**` strictly left-to-right (skipping `$...$` math spans) so two
/// valid bold spans on the same line (`**A** and **B**`) can NEVER cross-match on the text
/// between them. Hoists stray inner leading/trailing spaces outside `**...**`.
/// Normalizes fullwidth pipe `｜` (`\u{FF5C}`) to ASCII `|` outside inline code & math spans.
fn normalize_fullwidth_table_pipes(line: &str) -> String {
    if !line.contains('｜') {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(span_len) = match_inline_code_chars(&chars, i) {
                for &c in &chars[i..i + span_len] {
                    out.push(c);
                }
                i += span_len;
                continue;
            }
        }
        if chars[i] == '$' {
            if let Some(span_len) = match_inline_math_chars(&chars, i) {
                for &c in &chars[i..i + span_len] {
                    out.push(c);
                }
                i += span_len;
                continue;
            }
        }
        out.push(if chars[i] == '｜' { '|' } else { chars[i] });
        i += 1;
    }
    out
}

/// Returns the byte end of a genuine `$...$` / `$$...$$` math span starting at `start`,
/// rejecting currency spans like `$100 ... $200` so they never swallow bold markers in between.
fn find_math_span_end_for_bold(input: &str, start: usize) -> Option<usize> {
    let prev_bs = input[..start].bytes().rev().take_while(|&b| b == b'\\').count();
    if !prev_bs.is_multiple_of(2) {
        return None;
    }
    let is_dbl = input[start..].starts_with("$$");
    let dlen = if is_dbl { 2 } else { 1 };
    let delim = if is_dbl { "$$" } else { "$" };
    let rel = input[start + dlen..].find(delim)?;
    let inner = &input[start + dlen..start + dlen + rel];
    if !is_dbl {
        let trimmed = inner.trim();
        let has_latex = trimmed.contains('\\')
            || trimmed.contains('=')
            || trimmed.contains('^')
            || trimmed.contains('_');
        let starts_digit = trimmed.starts_with(|c: char| c.is_ascii_digit());
        if (starts_digit && !has_latex) || contains_cjk_outside_text(trimmed) {
            return None;
        }
    }
    Some(start + dlen + rel + dlen)
}

fn repair_paired_bold_boundaries(input: &str, stats: &mut CleanStats) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        // Skip valid `$...$` / `$$...$$` math spans untouched (never swallowing currency ranges)
        if bytes[i] == b'$' {
            if let Some(end) = find_math_span_end_for_bold(input, i) {
                out.push_str(&input[i..end]);
                i = end;
                continue;
            }
        }

        // Match opening `***` or `**` (not `****` and not escaped `\**`)
        let star_len = if i == 0 || (bytes[i - 1] != b'*' && bytes[i - 1] != b'\\') {
            if input[i..].starts_with("***") && !input[i..].starts_with("****") {
                3usize
            } else if input[i..].starts_with("**") && !input[i..].starts_with("***") {
                2usize
            } else {
                0usize
            }
        } else {
            0usize
        };
        if star_len > 0 {
            let delim = if star_len == 3 { "***" } else { "**" };
            let longer = if star_len == 3 { "****" } else { "***" };
            let body_start = i + star_len;
            // Find matching closing delimiter of identical width, skipping genuine `$...$` spans
            let mut j = body_start;
            let mut close_pos = None;
            while j + star_len <= bytes.len() {
                if bytes[j] == b'\n' {
                    break;
                }
                if bytes[j] == b'$' {
                    if let Some(end) = find_math_span_end_for_bold(input, j) {
                        j = end;
                        continue;
                    }
                }
                if input[j..].starts_with(delim)
                    && !input[j..].starts_with(longer)
                    && bytes[j - 1] != b'*'
                    && bytes[j - 1] != b'\\'
                {
                    close_pos = Some(j);
                    break;
                }
                let ch = input[j..].chars().next().unwrap();
                j += ch.len_utf8();
            }

            if let Some(end) = close_pos {
                let inner = &input[body_start..end];
                let has_inner_pad = inner.starts_with([' ', '\t']) || inner.ends_with([' ', '\t']);
                if has_inner_pad {
                    let trimmed = inner.trim();
                    let safe_to_hoist = !trimmed.is_empty()
                        && !trimmed.contains('$')
                        && !trimmed.contains('`')
                        && !trimmed.starts_with(['*', '/'])
                        && !trimmed.ends_with(['*', '/'])
                        && trimmed
                            .chars()
                            .any(|c| c.is_alphabetic() || (0x4E00..=0x9FFF).contains(&(c as u32)));
                    if safe_to_hoist {
                        let lead_len = inner.len() - inner.trim_start_matches([' ', '\t']).len();
                        let trail_len = inner.len() - inner.trim_end_matches([' ', '\t']).len();
                        let lead = &inner[..lead_len];
                        let trail = &inner[inner.len() - trail_len..];
                        out.push_str(lead);
                        out.push_str(delim);
                        out.push_str(trimmed);
                        out.push_str(delim);
                        out.push_str(trail);
                        stats.repaired_cjk_bolds += 1;
                        i = end + star_len;
                        continue;
                    }
                }
                // Valid paired bold/bold-italic span: copy verbatim and advance past closing delim
                out.push_str(&input[i..end + star_len]);
                i = end + star_len;
                continue;
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Returns true if a trimmed line can be a Markdown table row (standard `| a | b |` OR borderless `a | b`).
pub(crate) fn is_md_table_candidate_row(trimmed: &str) -> bool {
    if trimmed.is_empty()
        || !trimmed.contains('|')
        || trimmed.starts_with('>')
        || trimmed.starts_with("```")
    {
        return false;
    }
    // Must contain at least one unescaped `|` outside inline math/code
    split_md_table_cells(trimmed).len() >= 2
}

/// Returns true if a trimmed line is a valid GFM table separator row (standard OR borderless,
/// also tolerating Unicode em/en dashes `—` / `–` occasionally produced by LLMs).
pub(crate) fn is_md_table_separator(trimmed: &str) -> bool {
    if trimmed.is_empty()
        || !trimmed.contains('|')
        || !trimmed.chars().any(|c| matches!(c, '-' | '—' | '–'))
    {
        return false;
    }
    let cells = split_md_table_cells(trimmed);
    if cells.is_empty() {
        return false;
    }
    cells.iter().all(|cell| {
        let c = cell.trim();
        !c.is_empty()
            && c.chars().any(|ch| matches!(ch, '-' | '—' | '–'))
            && c.chars()
                .all(|ch| matches!(ch, '-' | '—' | '–' | ':' | ' '))
    })
}

/// If `chars[start..]` begins a valid inline code span (single or multi-backtick), returns its total char length.
fn match_inline_code_chars(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'`') {
        return None;
    }
    let mut tick_len = 0usize;
    while start + tick_len < chars.len() && chars[start + tick_len] == '`' {
        tick_len += 1;
    }
    let mut j = start + tick_len;
    while j + tick_len <= chars.len() {
        if chars[j] == '`' {
            let mut run = 0usize;
            while j + run < chars.len() && chars[j + run] == '`' {
                run += 1;
            }
            if run == tick_len {
                return Some((j + run) - start);
            }
            j += run;
            continue;
        }
        j += 1;
    }
    None
}

/// If `chars[start..]` begins a valid inline math span (`$...$` or `$$...$$`) in a table row,
/// returns its total char length. Rejects bare currency like `$100` or cross-column `$10/月 | $100/年`.
fn match_inline_math_chars(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'$') {
        return None;
    }
    let mut bs = 0usize;
    let mut k = start;
    while k > 0 && chars[k - 1] == '\\' {
        bs += 1;
        k -= 1;
    }
    if !bs.is_multiple_of(2) {
        return None;
    }

    let is_double = chars.get(start + 1) == Some(&'$');
    let delim_len = if is_double { 2 } else { 1 };
    let body_start = start + delim_len;
    if body_start >= chars.len() {
        return None;
    }
    if !is_double && (chars[body_start] == ' ' || chars[body_start] == '\t') {
        return None;
    }

    let mut j = body_start;
    while j + delim_len <= chars.len() {
        let hit = if is_double {
            chars[j] == '$' && chars[j + 1] == '$'
        } else {
            chars[j] == '$'
        };
        if hit {
            let mut cbs = 0usize;
            let mut ck = j;
            while ck > body_start && chars[ck - 1] == '\\' {
                cbs += 1;
                ck -= 1;
            }
            if cbs.is_multiple_of(2) {
                let inner = &chars[body_start..j];
                if inner.is_empty() {
                    return None;
                }
                if !is_double && (inner.last() == Some(&' ') || inner.last() == Some(&'\t')) {
                    return None;
                }
                if !is_double {
                    let has_latex = inner
                        .iter()
                        .any(|&c| matches!(c, '\\' | '=' | '^' | '_'));
                    let starts_digit = inner[0].is_ascii_digit();
                    let next_after = chars.get(j + 1).copied();
                    if starts_digit
                        && !has_latex
                        && (next_after.map(|c| c.is_ascii_digit()).unwrap_or(false)
                            || inner.contains(&'|')
                            || inner.iter().any(|&c| (0x4E00..=0x9FFF).contains(&(c as u32))))
                    {
                        return None;
                    }
                }
                return Some((j + delim_len) - start);
            }
        }
        j += 1;
    }
    None
}

/// Math- and code-aware Markdown table row splitter.
///
/// - Handles standard `| A | B |`, borderless `A | B`, and missing trailing pipe `| A | B`.
/// - NEVER splits on `|` inside valid `$...$`, `$$...$$`, `` `...` ``, or escaped `\|`.
/// - NEVER lets bare currency (`$100`) swallow subsequent columns.
/// - Unescapes `\|` -> `|` outside math while preserving `\|` inside LaTeX math (norm operator).
pub(crate) fn split_md_table_cells(row: &str) -> Vec<String> {
    let trimmed = row.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    // Strip optional outer leading/trailing unescaped pipes
    let mut slice = trimmed;
    if let Some(rest) = slice.strip_prefix('|') {
        slice = rest;
    }
    if slice.ends_with('|') && !slice.ends_with(r"\|") {
        slice = &slice[..slice.len() - 1];
    }

    let chars: Vec<char> = slice.chars().collect();
    let mut cells = Vec::new();
    let mut buf = String::new();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        // Escaped pipe `\|` outside math/code -> literal `|`
        if ch == '\\' && i + 1 < chars.len() && chars[i + 1] == '|' {
            buf.push('|');
            i += 2;
            continue;
        }

        // Inline code span (single or multi-backtick): copy verbatim
        if ch == '`' {
            if let Some(span_len) = match_inline_code_chars(&chars, i) {
                for &c in &chars[i..i + span_len] {
                    buf.push(c);
                }
                i += span_len;
                continue;
            }
        }

        // Valid inline math span (`$...$` / `$$...$$`): copy verbatim (preserving `\|` norms)
        if ch == '$' {
            if let Some(span_len) = match_inline_math_chars(&chars, i) {
                for &c in &chars[i..i + span_len] {
                    buf.push(c);
                }
                i += span_len;
                continue;
            }
        }

        if ch == '|' {
            cells.push(buf.trim().to_string());
            buf.clear();
            i += 1;
            continue;
        }

        buf.push(ch);
        i += 1;
    }

    cells.push(buf.trim().to_string());
    cells
}

/// Re-escapes bare `|` characters outside math/code inside a cell so Stage 4 splits identically.
fn escape_cell_pipes_outside_math_and_code(cell: &str) -> String {
    if !cell.contains('|') {
        return cell.to_string();
    }
    let chars: Vec<char> = cell.chars().collect();
    let mut out = String::with_capacity(cell.len() + 2);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '`' {
            if let Some(span_len) = match_inline_code_chars(&chars, i) {
                for &c in &chars[i..i + span_len] {
                    out.push(c);
                }
                i += span_len;
                continue;
            }
        }
        if ch == '$' {
            if let Some(span_len) = match_inline_math_chars(&chars, i) {
                for &c in &chars[i..i + span_len] {
                    out.push(c);
                }
                i += span_len;
                continue;
            }
        }
        if ch == '|' {
            out.push('\\');
            out.push('|');
        } else {
            out.push(ch);
        }
        i += 1;
    }
    out
}

fn repair_md_table_block(rows: &[String]) -> Vec<String> {
    let parsed_rows: Vec<Vec<String>> = rows.iter().map(|r| split_md_table_cells(r)).collect();
    let max_cols = parsed_rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if max_cols == 0 {
        return rows.to_vec();
    }

    parsed_rows
        .into_iter()
        .enumerate()
        .map(|(row_idx, mut cells)| {
            while cells.len() < max_cols {
                if row_idx == 1 {
                    cells.push("---".to_string());
                } else {
                    cells.push(String::new());
                }
            }
            if row_idx == 1 {
                // Normalize Unicode em/en dashes in separator row to standard ASCII `---`
                for cell in &mut cells {
                    if cell.contains('—') || cell.contains('–') {
                        let trimmed = cell.trim();
                        let left = if trimmed.starts_with(':') { ":" } else { "" };
                        let right = if trimmed.ends_with(':') { ":" } else { "" };
                        *cell = format!("{left}---{right}");
                    }
                }
            }
            let escaped: Vec<String> = cells
                .into_iter()
                .map(|c| escape_cell_pipes_outside_math_and_code(&c))
                .collect();
            format!("| {} |", escaped.join(" | "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_table_cells_safely_with_math_pipes_and_borderless_rows() {
        let cells = split_md_table_cells(r"范数 | $\|x\|_2 \leq 1$ | $|a| + |b|$ | `x | y`");
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[0], "范数");
        assert_eq!(cells[1], r"$\|x\|_2 \leq 1$");
        assert_eq!(cells[2], r"$|a| + |b|$");
        assert_eq!(cells[3], "`x | y`");
    }

    #[test]
    fn wraps_bare_align_environment_into_display_math() {
        let input = "\\begin{align*}\na &= b + c \\\\\nd &= e\n\\end{align*}";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert!(out.starts_with("$$\n\\begin{align*}"));
        assert!(out.ends_with("\\end{align*}\n$$"));
        assert_eq!(stats.normalized_math_delimiters, 1);
    }

    #[test]
    fn never_mutates_latex_delimiters_inside_inline_code_and_preserves_escaped_table_pipes() {
        let input = "使用正则 `\\(foo\\)` 和 `\\[bar\\]` 匹配，而真实公式是 \\(x^2\\)。\n\n\
| 表达式 | 说明 |\n\
| --- | --- |\n\
| a \\| b | 逻辑或 |";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert!(out.contains(r"`\(foo\)`"));
        assert!(out.contains(r"`\[bar\]`"));
        assert!(out.contains("$x^2$"));
        // Escaped pipe in table cell must remain escaped so Stage 4 keeps 2 columns
        let last_row = out.lines().last().unwrap();
        assert_eq!(split_md_table_cells(last_row), vec!["a | b", "逻辑或"]);
    }

    #[test]
    fn unclosed_display_math_does_not_swallow_following_document() {
        let input = "$$\nx = 1\n\n## 后续章节\n\n公式 \\(y = 2\\)";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert!(out.contains("$y = 2$"));
    }

    #[test]
    fn preserves_escaped_cjk_brackets_and_parens_as_prose() {
        let input = "请点击 \\[确定\\] 按钮 \\(见下文\\)，再验证公式 \\(a + b = c\\)。\n\\[仅作标注\\]";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert!(out.contains(r"\[确定\]"));
        assert!(out.contains(r"\(见下文\)"));
        assert!(out.contains(r"\[仅作标注\]"));
        assert!(out.contains("$a + b = c$"));
        assert_eq!(stats.normalized_math_delimiters, 1);
    }

    #[test]
    fn currency_in_table_cells_never_swallows_columns_and_nested_fences_stay_intact() {
        let row1 = "| 套餐 | $100 | 说明 |";
        assert_eq!(split_md_table_cells(row1), vec!["套餐", "$100", "说明"]);

        let row2 = "| 方案A | $10/月 | $100/年 |";
        assert_eq!(split_md_table_cells(row2), vec!["方案A", "$10/月", "$100/年"]);

        let nested = "````markdown\n```python\n\\(not_math\\)\n```\n````\n\n公式 \\(x+1\\)";
        let mut stats = CleanStats::default();
        let out = repair_syntax(nested, &mut stats);
        assert!(out.contains(r"\(not_math\)"));
        assert!(out.contains("$x+1$"));
        assert_eq!(stats.normalized_math_delimiters, 1);
    }

    #[test]
    fn repairs_missing_cjk_heading_space_and_space_padded_bold_without_touching_hashtags() {
        let input = "##核心结论\n###（一）实验设置\n#标签不处理\n这里有 ** 重要发现 ** 与 **二次验证 **，但保留 `** 源码 **`。";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert!(out.contains("## 核心结论"));
        assert!(out.contains("### （一）实验设置"));
        assert!(out.contains("#标签不处理"));
        assert!(out.contains("**重要发现**"));
        assert!(out.contains("**二次验证**"));
        assert!(out.contains("`** 源码 **`"));
        assert_eq!(stats.repaired_cjk_bolds, 2);
    }

    #[test]
    fn recovers_gemini_and_app_double_escaped_stripped_and_bare_latex_with_safe_guards() {
        let input = "双重转义 \\\\(E = mc^2\\\\) 与 \\$ \\alpha + \\beta \\$。\n\n\
\\\\[\n\
\\int_0^1 x^2 dx = \\frac{1}{3}\n\
\\\\]\n\n\
去反斜杠行内 ( \\frac{a}{b} + \\sqrt{x} ) 与块级：\n\
[ \\sum_{i=1}^n i = \\frac{n(n+1)}{2} ]\n\n\
裸公式行：\n\
\\nabla \\cdot \\mathbf{E} = \\frac{\\rho}{\\varepsilon_0}\n\n\
误报保护：价格 \\$100 到 \\$200，链接 [论文](https://example.com/a)，路径 C:\\Users\\test\\file.txt，中文括注（例如 \\alpha 符号）。";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert!(out.contains("$E = mc^2$"), "got: {out}");
        assert!(out.contains(r"$\alpha + \beta$"), "got: {out}");
        assert!(out.contains("$$\n\\int_0^1 x^2 dx = \\frac{1}{3}\n$$"), "got: {out}");
        assert!(out.contains(r"$\frac{a}{b} + \sqrt{x}$"), "got: {out}");
        assert!(out.contains(r"$$\sum_{i=1}^n i = \frac{n(n+1)}{2}$$"), "got: {out}");
        assert!(
            out.contains("$$\n\\nabla \\cdot \\mathbf{E} = \\frac{\\rho}{\\varepsilon_0}\n$$"),
            "got: {out}"
        );
        // Negative guards: currency, markdown links, Windows path, CJK prose must stay untouched
        assert!(out.contains(r"\$100 到 \$200"), "currency must stay escaped: {out}");
        assert!(out.contains("[论文](https://example.com/a)"), "link must stay intact: {out}");
        assert!(out.contains(r"C:\Users\test\file.txt"), "windows path must stay intact: {out}");
        assert!(out.contains("（例如 \\alpha 符号）"), "cjk prose must stay intact: {out}");
    }

    #[test]
    fn never_splits_parenthesized_latex_inside_existing_dollar_math() {
        let input = r"沉淀 $\alpha_2(\mathrm{Ti}_3\mathrm{Al})$ 脆性相，热导率 $16\text{–}22\,\mathrm{W/(m\cdot K)}$，以及 **$\mathrm{Ti}_3\mathrm{Al}(\alpha_2,\,\mathrm{DO}_{19})$**。";
        let mut stats = CleanStats::default();
        let out = repair_syntax(input, &mut stats);
        assert_eq!(out, input, "parentheses inside $...$ must never be rewritten");
        assert_eq!(stats.normalized_math_delimiters, 0);
    }
}
