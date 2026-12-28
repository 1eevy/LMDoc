//! Conservative, high-confidence LaTeX math sanitizer for PDF-OCR (MinerU/Mathpix/Nougat/Marker),
//! legacy TeX 2.09 / RevTeX, and dirty LLM formulas.
//!
//! Every transformation is strictly conservative:
//! - Valid LaTeX/AMS/KaTeX/physics/chemistry commands are NEVER altered.
//! - Content inside `\text{...}` / `\textrm{...}` / `\mbox{...}` is preserved verbatim.
//! - Structural repairs (double scripts, unmatched `\left`/`\right`, truncated `{}`) only fire
//!   on provably invalid LaTeX that would otherwise hard-error in KaTeX or OMML.

use crate::parser::is_known_latex_command;

/// Runs all conservative, high-confidence LaTeX repairs in a deterministic pipeline so both
/// KaTeX preview/PDF and Word native OMML render cleanly.
pub fn sanitize_latex(raw: &str) -> String {
    let s = strip_invisible_chars(raw);
    let s = repair_over_escaped_norms(&s);
    let s = strip_trailing_lone_backslash(&s);
    let s = unwrap_inline_math_in_text(&s);
    let s = normalize_ocr_unicode_outside_text(&s);
    let s = repair_glued_latex_macros(&s);
    let s = normalize_legacy_aliases(&s);
    let s = repair_double_scripts(&s);
    let s = balance_left_right_delimiters(&s);
    balance_braces(&s)
}

fn strip_invisible_chars(input: &str) -> String {
    input
        .chars()
        .filter(|&c| !matches!(c, '\u{200B}' | '\u{FEFF}' | '\u{2060}' | '\u{00AD}'))
        .collect()
}

/// Repairs over-escaped norm delimiters produced by nested LLM/Markdown/JSON escaping,
/// e.g. `\left\\\\|` -> `\left\|` and `\right\\\\|` -> `\right\|`.
fn repair_over_escaped_norms(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let rest = &input[i..];
            let matched_prefix = [
                r"\left", r"\right", r"\Biggl", r"\Biggr", r"\biggl", r"\biggr", r"\Bigl",
                r"\Bigr", r"\bigl", r"\bigr", r"\Bigg", r"\bigg", r"\Big", r"\big",
            ]
            .iter()
            .copied()
            .find(|&p| rest.starts_with(p));

            if let Some(prefix) = matched_prefix {
                let after = &rest[prefix.len()..];
                let bs_count = after.bytes().take_while(|&b| b == b'\\').count();
                if bs_count >= 2 && after.as_bytes().get(bs_count) == Some(&b'|') {
                    out.push_str(prefix);
                    out.push_str(r"\|");
                    i += prefix.len() + bs_count + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Drops a single dangling `\` at the very end of a truncated OCR formula (never touches `\\`).
fn strip_trailing_lone_backslash(input: &str) -> String {
    let trimmed = input.trim_end();
    let bs_tail = trimmed.bytes().rev().take_while(|&b| b == b'\\').count();
    if bs_tail % 2 == 1 {
        trimmed[..trimmed.len() - 1].to_string()
    } else {
        input.to_string()
    }
}

/// Unwraps nested `$...$` inside `\text{...}` / `\textrm{...}` / `\mbox{...}` (common in
/// RevTeX & Mathpix OCR, e.g. `\text{for $x > 0$}` -> `\text{for }x > 0`), which otherwise
/// confuses both KaTeX and OMML. Preserves escaped `\$`.
fn unwrap_inline_math_in_text(input: &str) -> String {
    if !input.contains('$') {
        return input.to_string();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 8);
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '\\' {
            if let Some(end) = match_text_group(&chars, i) {
                let group: String = chars[i..end].iter().collect();
                if let Some(brace_pos) = group.find('{') {
                    let prefix_cmd = &group[..brace_pos];
                    let body = &group[brace_pos + 1..group.len().saturating_sub(1)];
                    if has_unescaped_dollar_pair(body) {
                        out.push_str(&split_text_with_inline_math(prefix_cmd, body));
                        i = end;
                        continue;
                    }
                }
                out.push_str(&group);
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    out
}

fn has_unescaped_dollar_pair(body: &str) -> bool {
    let mut count = 0usize;
    let mut escaped = false;
    for ch in body.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '$' {
            count += 1;
        }
    }
    count >= 2 && count.is_multiple_of(2)
}

fn split_text_with_inline_math(prefix_cmd: &str, body: &str) -> String {
    let mut out = String::with_capacity(body.len() + 16);
    let mut cur = String::new();
    let mut in_math = false;
    let mut escaped = false;

    for ch in body.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            cur.push(ch);
            escaped = true;
            continue;
        }
        if ch == '$' {
            if in_math {
                out.push_str(&cur);
            } else if !cur.is_empty() {
                out.push_str(prefix_cmd);
                out.push('{');
                out.push_str(&cur);
                out.push('}');
            }
            cur.clear();
            in_math = !in_math;
            continue;
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        if in_math {
            out.push_str(&cur);
        } else {
            out.push_str(prefix_cmd);
            out.push('{');
            out.push_str(&cur);
            out.push('}');
        }
    }
    out
}

/// Normalizes unambiguous OCR fullwidth math operators/punctuation (`＝`, `＋`, `－`, `＜`, `＞`,
/// `（`, `）`, `，`, `：`), Unicode minus (`−`), and Unicode superscript digits (`²`, `³`, `⁻¹`)
/// ONLY outside `\text{...}` / `\textrm{...}` / `\mbox{...}` / `\hbox{...}` groups.
fn normalize_ocr_unicode_outside_text(input: &str) -> String {
    let needs_work = input.chars().any(|c| {
        matches!(
            c,
            '＝' | '＋'
                | '－'
                | '＜'
                | '＞'
                | '（'
                | '）'
                | '，'
                | '：'
                | '−'
                | '⁰'
                | '¹'
                | '²'
                | '³'
                | '⁴'
                | '⁵'
                | '⁶'
                | '⁷'
                | '⁸'
                | '⁹'
                | '⁻'
        )
    });
    if !needs_work {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len() + 8);
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '\\' {
            if let Some(end) = match_text_group(&chars, i) {
                for &c in &chars[i..end] {
                    out.push(c);
                }
                i = end;
                continue;
            }
        }
        if let Some(first_sup) = unicode_superscript_char(chars[i]) {
            let mut sup = String::new();
            sup.push(first_sup);
            let mut j = i + 1;
            while j < chars.len() {
                if let Some(next_sup) = unicode_superscript_char(chars[j]) {
                    sup.push(next_sup);
                    j += 1;
                } else {
                    break;
                }
            }
            out.push_str("^{");
            out.push_str(&sup);
            out.push('}');
            i = j;
            continue;
        }
        let mapped = match chars[i] {
            '＝' => '=',
            '＋' => '+',
            '－' | '−' => '-',
            '＜' => '<',
            '＞' => '>',
            '（' => '(',
            '）' => ')',
            '，' => ',',
            '：' => ':',
            other => other,
        };
        out.push(mapped);
        i += 1;
    }

    out
}

fn unicode_superscript_char(c: char) -> Option<char> {
    match c {
        '⁰' => Some('0'),
        '¹' => Some('1'),
        '²' => Some('2'),
        '³' => Some('3'),
        '⁴' => Some('4'),
        '⁵' => Some('5'),
        '⁶' => Some('6'),
        '⁷' => Some('7'),
        '⁸' => Some('8'),
        '⁹' => Some('9'),
        '⁻' => Some('-'),
        _ => None,
    }
}

/// If `chars[start..]` begins a `\text{...}` / `\textrm{...}` / `\mbox{...}` / `\hbox{...}` group,
/// returns the exclusive end char index of that balanced group.
fn match_text_group(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'\\') {
        return None;
    }
    let mut j = start + 1;
    while j < chars.len() && chars[j].is_ascii_alphabetic() {
        j += 1;
    }
    let cmd: String = chars[start + 1..j].iter().collect();
    if !matches!(
        cmd.as_str(),
        "text" | "textrm" | "textbf" | "textit" | "textsf" | "texttt" | "textnormal" | "mbox"
            | "hbox" | "intertext" | "shortintertext"
    ) {
        return None;
    }
    while j < chars.len() && chars[j].is_whitespace() {
        j += 1;
    }
    if chars.get(j) != Some(&'{') {
        return None;
    }
    let mut depth = 0usize;
    while j < chars.len() {
        match chars[j] {
            '\\' if j + 1 < chars.len() => j += 2,
            '{' => {
                depth += 1;
                j += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                j += 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => j += 1,
        }
    }
    Some(chars.len())
}

/// Repairs glued LaTeX control sequences commonly produced by PDF-OCR tools or LLMs omitting a
/// space after a Greek letter, operator, or font switch (e.g. `\mathbf{\deltaH}` -> `\mathbf{\delta H}`,
/// `\DeltaE` -> `\Delta E`, `\partialt` -> `\partial t`, `{\bfM}` -> `{\bf M}`, `\vecM` -> `\vec{M}`).
/// Never mutates any valid known LaTeX command or `\text{...}` prose.
pub fn repair_glued_latex_macros(latex: &str) -> String {
    const SYMBOL_PREFIXES: &[&str] = &[
        "varepsilon", "vartheta", "varsigma", "varkappa", "upsilon", "epsilon", "omicron",
        "partial", "lambda", "varphi", "varrho", "varpi", "Lambda", "alpha", "gamma", "delta",
        "theta", "kappa", "sigma", "omega", "nabla", "times", "infty", "Delta", "Gamma", "Theta",
        "Sigma", "Omega", "beta", "zeta", "iota", "cdot", "perp", "hbar", "eta", "rho", "tau",
        "phi", "chi", "psi", "Phi", "Psi", "mu", "nu", "xi", "pi", "Pi", "Xi",
    ];
    const SCOPED_PREFIXES: &[&str] = &["cal", "rm", "bf", "it"];
    const WRAPPER_PREFIXES: &[&str] = &[
        "mathcal", "mathbf", "mathrm", "mathbb", "tilde", "vec", "hat", "bar",
    ];

    let bytes = latex.as_bytes();
    let mut out = String::with_capacity(latex.len() + 8);
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                out.push_str(r"\\");
                i += 2;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                    end += 1;
                }
                let cmd = &latex[start..end];
                if !is_known_latex_command(cmd) {
                    if let Some((prefix, rest)) =
                        match_glued_symbol(cmd, SYMBOL_PREFIXES, SCOPED_PREFIXES)
                    {
                        out.push('\\');
                        out.push_str(prefix);
                        out.push(' ');
                        out.push_str(rest);
                        i = end;
                        continue;
                    }
                    if let Some((prefix, rest)) = match_glued_wrapper(cmd, WRAPPER_PREFIXES) {
                        out.push('\\');
                        out.push_str(prefix);
                        out.push('{');
                        out.push_str(rest);
                        out.push('}');
                        i = end;
                        continue;
                    }
                }
                out.push('\\');
                out.push_str(cmd);
                i = end;
                continue;
            }
        }
        let ch = latex[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn match_glued_symbol<'a>(
    cmd: &'a str,
    symbol_prefixes: &[&'static str],
    scoped_prefixes: &[&'static str],
) -> Option<(&'static str, &'a str)> {
    for &prefix in symbol_prefixes {
        if let Some(rest) = cmd.strip_prefix(prefix) {
            if rest.is_empty() {
                continue;
            }
            let prefix_lower = prefix.as_bytes()[0].is_ascii_lowercase();
            let rest_first = rest.as_bytes()[0];
            let valid = (prefix_lower && rest_first.is_ascii_uppercase())
                || (!prefix_lower && rest_first.is_ascii_uppercase() && rest.len() <= 3)
                || (!prefix_lower && rest.len() == 1 && rest_first.is_ascii_lowercase())
                || (prefix_lower
                    && prefix.len() >= 4
                    && rest.len() == 1
                    && rest_first.is_ascii_lowercase());
            if valid {
                return Some((prefix, rest));
            }
        }
    }
    for &prefix in scoped_prefixes {
        if let Some(rest) = cmd.strip_prefix(prefix) {
            if !rest.is_empty() && rest.as_bytes()[0].is_ascii_uppercase() {
                return Some((prefix, rest));
            }
        }
    }
    None
}

fn match_glued_wrapper<'a>(
    cmd: &'a str,
    wrapper_prefixes: &[&'static str],
) -> Option<(&'static str, &'a str)> {
    for &prefix in wrapper_prefixes {
        if let Some(rest) = cmd.strip_prefix(prefix) {
            if rest.len() == 1 && rest.as_bytes()[0].is_ascii_uppercase() {
                return Some((prefix, rest));
            }
        }
    }
    None
}

/// Normalizes unambiguous legacy/MathJax/PDF-OCR aliases to standard KaTeX+OMML equivalents.
fn normalize_legacy_aliases(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                out.push_str(r"\\");
                i += 2;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                    end += 1;
                }
                let cmd = &input[start..end];
                match cmd {
                    "operatornamewithlimits" => out.push_str(r"\operatorname*"),
                    "widebar" | "overbar" => out.push_str(r"\overline"),
                    "underbar" => out.push_str(r"\underline"),
                    "ddfrac" => out.push_str(r"\dfrac"),
                    "hdots" => out.push_str(r"\dots"),
                    "dotsb" | "dotsi" | "dotsm" => out.push_str(r"\cdots"),
                    "dotsc" | "dotso" => out.push_str(r"\ldots"),
                    "hbox" => out.push_str(r"\text"),
                    "coloneq" => out.push_str(r"\coloneqq"),
                    "eqcolon" => out.push_str(r"\eqqcolon"),
                    "sb" => out.push('_'),
                    "sp" => out.push('^'),
                    _ => {
                        out.push('\\');
                        out.push_str(cmd);
                    }
                }
                i = end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Conservatively repairs PDF-OCR `Double subscript` / `Double superscript` hard errors:
/// - `x_a_b` -> `{x_a}_b`, `x_{a}_{b}` -> `{x_{a}}_{b}`
/// - `x^a^b` -> `{x^a}^b`, `x^{a}^{b}` -> `{x^{a}}^{b}`
/// - `f'^2` / `M''^{2}` / `f_i'^2` -> `{f'}^2` / `{M''}^{2}` / `{f_i'}^2`
///
/// Never modifies valid single sub/sup pairs (`x_i^2`, `x^2_i`) or content inside `\text{...}`.
fn repair_double_scripts(input: &str) -> String {
    if !input.contains('_') && !input.contains('^') {
        return input.to_string();
    }
    repair_double_scripts_inner(input)
}

fn repair_double_scripts_inner(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 8);
    let mut i = 0;

    let mut atom_out_start: Option<usize> = None;
    let mut has_sub = false;
    let mut has_sup = false;

    while i < chars.len() {
        let ch = chars[i];

        if ch.is_whitespace() {
            out.push(ch);
            i += 1;
            continue;
        }

        if ch == '\\' {
            if let Some(end) = match_text_group(&chars, i) {
                atom_out_start = Some(out.len());
                has_sub = false;
                has_sup = false;
                for &c in &chars[i..end] {
                    out.push(c);
                }
                i = end;
                continue;
            }
            if i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic() {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let cmd: String = chars[i + 1..j].iter().collect();
                if cmd == "limits" || cmd == "nolimits" {
                    out.push('\\');
                    out.push_str(&cmd);
                    i = j;
                    continue;
                }
                atom_out_start = Some(out.len());
                has_sub = false;
                has_sup = false;
                out.push('\\');
                out.push_str(&cmd);
                i = j;
                continue;
            }
            // Escaped single char like `\{` or `\|` or `\\`
            atom_out_start = Some(out.len());
            has_sub = false;
            has_sup = false;
            out.push(ch);
            if i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if ch == '{' {
            let end = consume_balanced_braces(&chars, i);
            let inner: String = chars[i + 1..end.saturating_sub(1)].iter().collect();
            atom_out_start = Some(out.len());
            has_sub = false;
            has_sup = false;
            out.push('{');
            out.push_str(&repair_double_scripts_inner(&inner));
            if end > i + 1 && chars.get(end - 1) == Some(&'}') {
                out.push('}');
            }
            i = end;
            continue;
        }

        if ch == '\'' {
            if atom_out_start.is_some() {
                has_sup = true;
            }
            out.push(ch);
            i += 1;
            continue;
        }

        if ch == '_' || ch == '^' {
            let is_sub = ch == '_';
            if (is_sub && has_sub) || (!is_sub && has_sup) {
                if let Some(start) = atom_out_start {
                    out.insert(start, '{');
                    out.push('}');
                }
                has_sub = is_sub;
                has_sup = !is_sub;
            } else if is_sub {
                has_sub = true;
            } else {
                has_sup = true;
            }
            out.push(ch);
            i += 1;
            // Emit the script argument immediately so it stays bound to the current atom
            while i < chars.len() && chars[i].is_whitespace() {
                out.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                if chars[i] == '{' {
                    let end = consume_balanced_braces(&chars, i);
                    let inner: String = chars[i + 1..end.saturating_sub(1)].iter().collect();
                    out.push('{');
                    out.push_str(&repair_double_scripts_inner(&inner));
                    if end > i + 1 && chars.get(end - 1) == Some(&'}') {
                        out.push('}');
                    }
                    i = end;
                } else if chars[i] == '\\' && i + 1 < chars.len() {
                    if chars[i + 1].is_ascii_alphabetic() {
                        let mut j = i + 1;
                        while j < chars.len() && chars[j].is_ascii_alphabetic() {
                            j += 1;
                        }
                        for &c in &chars[i..j] {
                            out.push(c);
                        }
                        i = j;
                    } else {
                        out.push(chars[i]);
                        out.push(chars[i + 1]);
                        i += 2;
                    }
                } else {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            continue;
        }

        atom_out_start = Some(out.len());
        has_sub = false;
        has_sup = false;
        out.push(ch);
        i += 1;
    }

    out
}

fn consume_balanced_braces(chars: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut j = start;
    while j < chars.len() {
        match chars[j] {
            '\\' if j + 1 < chars.len() => j += 2,
            '{' => {
                depth += 1;
                j += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                j += 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => j += 1,
        }
    }
    chars.len()
}

/// Conservatively balances unmatched `\left` / `\right` delimiters (a top cause of KaTeX hard
/// errors in PDF-OCR multi-line broken equations):
/// - Orphan `\right<delim>` without a matching `\left` drops the `\right` prefix (preserving `<delim>`).
/// - Unclosed `\left` before a row break `\\` or end-of-expression gets a matching invisible `\right.`.
fn balance_left_right_delimiters(input: &str) -> String {
    if !input.contains(r"\left") && !input.contains(r"\right") {
        return input.to_string();
    }

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 16);
    let mut open_left: usize = 0;
    let mut i = 0;

    while i < bytes.len() {
        // Row separator `\\` cannot be crossed by `\left...\right` in LaTeX/KaTeX
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'\\') {
            while open_left > 0 {
                out.push_str(r"\right.");
                open_left -= 1;
            }
            out.push_str(r"\\");
            i += 2;
            continue;
        }

        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                end += 1;
            }
            let cmd = &input[start..end];
            if cmd == "left" {
                open_left += 1;
                out.push_str(r"\left");
                i = end;
                continue;
            }
            if cmd == "right" {
                if open_left > 0 {
                    open_left -= 1;
                    out.push_str(r"\right");
                    i = end;
                    continue;
                }
                // Orphan `\right`: skip `\right` and drop `.` if it was `\right.`
                let mut next_i = end;
                while next_i < bytes.len() && bytes[next_i] == b' ' {
                    next_i += 1;
                }
                if bytes.get(next_i) == Some(&b'.') {
                    i = next_i + 1;
                } else {
                    i = end;
                }
                continue;
            }
            if cmd == "end" {
                while open_left > 0 {
                    out.push_str(r"\right.");
                    open_left -= 1;
                }
            }
            out.push('\\');
            out.push_str(cmd);
            i = end;
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    while open_left > 0 {
        out.push_str(r"\right.");
        open_left -= 1;
    }

    out
}

/// Conservatively balances unmatched `{` and `}` braces in truncated OCR formulas:
/// - Drops stray `}` at depth 0.
/// - Appends missing `}` at the end when unclosed depth is small (`1..=4`).
fn balance_braces(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 4);
    let mut depth: usize = 0;
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next_ch = input[i + 1..].chars().next().unwrap();
            out.push('\\');
            out.push(next_ch);
            i += 1 + next_ch.len_utf8();
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                out.push('{');
                i += 1;
            }
            b'}' => {
                if depth > 0 {
                    depth -= 1;
                    out.push('}');
                }
                i += 1;
            }
            _ => {
                let ch = input[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    if (1..=4).contains(&depth) {
        for _ in 0..depth {
            out.push('}');
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_pdf_ocr_glued_macros_fullwidth_ops_and_legacy_aliases() {
        assert_eq!(sanitize_latex(r"\mathbf{\deltaH}"), r"\mathbf{\delta H}");
        assert_eq!(
            sanitize_latex(r"E_{\rm eff} ＝ \ddfrac{1}{2} \widebar{M} \dotsb \operatornamewithlimits{arg\,max}_x"),
            r"E_{\rm eff} = \dfrac{1}{2} \overline{M} \cdots \operatorname*{arg\,max}_x"
        );
        // Fullwidth operators inside \text{...} must remain untouched
        assert_eq!(
            sanitize_latex(r"x ＝ 1 \text{（A＋B）}"),
            r"x = 1 \text{（A＋B）}"
        );
    }

    #[test]
    fn repairs_prime_double_superscript_unmatched_left_right_and_braces() {
        assert_eq!(sanitize_latex(r"f'^2(x) + M''^{2}"), r"{f'}^2(x) + {M''}^{2}");
        assert_eq!(
            sanitize_latex(r"\left( a + b \\ + c \right)"),
            r"\left( a + b \right.\\ + c )"
        );
        assert_eq!(sanitize_latex(r"\frac{a}{b"), r"\frac{a}{b}");
        assert_eq!(sanitize_latex(r"x + y}"), r"x + y");
        assert_eq!(sanitize_latex(r"a + b\"), r"a + b");
    }

    #[test]
    fn preserves_valid_commands_and_escaped_braces() {
        let valid = r"\{ x \in \mathbb{R} \mid \varepsilon \le \vartheta \}";
        assert_eq!(sanitize_latex(valid), valid);
    }
}
