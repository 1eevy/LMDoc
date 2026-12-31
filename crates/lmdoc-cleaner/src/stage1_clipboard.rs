use crate::{CleanStats, ClipboardInput};
use regex::Regex;
use std::sync::OnceLock;

/// Stage 1: Intelligent Dual-Track Clipboard Extraction (Copy Button vs. Web Drag-Select).
///
/// - **Copy-Button Track (`text/plain` is genuine Markdown)**:
///   Many LLM web UIs (ChatGPT, DeepSeek, Claude, Gemini, Kimi, Qwen) write clean Markdown
///   to `text/plain` when clicking their official "Copy" button (and sometimes also attach
///   styled `text/html`). When `plain` already carries genuine Markdown syntax (and is NOT
///   a drag-selection with stripped math DOM), we preserve `plain` directly so code fence
///   languages, footnotes, and raw LaTeX stay 100% lossless.
/// - **Drag-Select Track (`text/html` has richer semantics than `text/plain`)**:
///   When a user drag-selects text on a webpage (`Cmd/Ctrl+C`), `text/plain` loses headings,
///   bold, links, code fences, and tables, and duplicates KaTeX/MathJax formulas. In that
///   case we switch to the HTML track, strip UI chrome (`<button>`, `<svg>`, `<style>`),
///   recover KaTeX / MathJax / `data-math` LaTeX using balanced tag scanning, preserve
///   `<pre><code>` / `<ol>` / `<a>` / `<blockquote>`, and pass `<table>` verbatim to Stage 4.
pub fn extract_clipboard(input: &ClipboardInput, stats: &mut CleanStats) -> String {
    let Some(html) = input.html.as_deref() else {
        return input.plain.clone();
    };
    if html.trim().is_empty() {
        return input.plain.clone();
    }

    let html_has_math_dom = has_rendered_math_dom(html);
    let plain_has_raw_math = plain_has_latex_delimiters(&input.plain);

    // If HTML contains rendered math DOM (KaTeX/MathJax/Gemini data-math) while `plain` has
    // zero raw LaTeX delimiters, this is unambiguously a rendered webpage drag-selection:
    // always prefer the HTML track so math is recovered cleanly instead of duplicated plain text.
    let force_html_for_math = html_has_math_dom && !plain_has_raw_math;

    if !force_html_for_math && !input.plain.trim().is_empty() && looks_like_markdown(&input.plain, html) {
        return input.plain.clone();
    }

    if !has_rich_semantic_html(html) {
        return input.plain.clone();
    }

    stats.used_html_track = true;
    html_to_clean_markdown(html, stats)
}

fn plain_has_latex_delimiters(plain: &str) -> bool {
    if plain.contains("$$") || plain.contains(r"\[") || plain.contains(r"\(") {
        return true;
    }
    // Avoid treating bare currency like `$100` as raw LaTeX math
    static INLINE_TEX_RE: OnceLock<Regex> = OnceLock::new();
    let re = INLINE_TEX_RE.get_or_init(|| Regex::new(r"\$[^$\n]{1,120}\$").unwrap());
    re.find_iter(plain).any(|m| {
        let s = m.as_str();
        let inner = &s[1..s.len() - 1];
        !inner.starts_with(' ')
            && !inner.ends_with(' ')
            && (inner.contains('\\')
                || inner.contains('^')
                || inner.contains('_')
                || inner.contains('=')
                || !inner.starts_with(|c: char| c.is_ascii_digit()))
    })
}

fn has_rendered_math_dom(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("class=\"katex")
        || lower.contains("class='katex")
        || lower.contains("katex-mathml")
        || lower.contains("katex-display")
        || lower.contains("application/x-tex")
        || lower.contains("math/tex")
        || lower.contains("<mjx-container")
        || lower.contains("<math-inline")
        || lower.contains("<math-block")
        || lower.contains("<ms-katex")
        || lower.contains("<math ")
        || lower.contains("<math>")
        || lower.contains("ql-formula")
        || lower.contains("data-math=")
        || lower.contains("data-latex=")
        || lower.contains("data-formula=")
        || lower.contains("data-tex=")
        || lower.contains("data-custom-copy-text=")
}

/// Heuristic detector distinguishing LLM Copy-Button Markdown from drag-selected plain text.
///
/// Guards against false positives such as a drag-selected Python/Shell `<pre>` snippet whose
/// `# comment` line resembles an ATX heading.
fn looks_like_markdown(plain: &str, html: &str) -> bool {
    static MD_HEADING_RE: OnceLock<Regex> = OnceLock::new();
    static MD_BOLD_RE: OnceLock<Regex> = OnceLock::new();
    static MD_LINK_RE: OnceLock<Regex> = OnceLock::new();
    static MD_TABLE_SEP_RE: OnceLock<Regex> = OnceLock::new();
    static MD_BULLET_RE: OnceLock<Regex> = OnceLock::new();
    static MD_QUOTE_RE: OnceLock<Regex> = OnceLock::new();
    static MD_INLINE_CODE_RE: OnceLock<Regex> = OnceLock::new();

    let mut score = 0u32;

    if plain.contains("```") || plain.contains("~~~") {
        score += 3;
    }
    if plain.contains("$$") || plain.contains(r"\[") || plain.contains(r"\(") {
        score += 3;
    } else if plain_has_latex_delimiters(plain) {
        // Inline `$...$` math (currency-guarded) in `text/plain` is a strong Copy-Button signal:
        // browsers never emit `$...$` around rendered KaTeX/MathJax on drag-select.
        score += 2;
    }
    let bold_re = MD_BOLD_RE.get_or_init(|| Regex::new(r"\*\*[^*\n]{1,80}\*\*").unwrap());
    if bold_re.is_match(plain) {
        score += 2;
    }
    let link_re =
        MD_LINK_RE.get_or_init(|| Regex::new(r"\[[^\]\n]+\]\(https?://[^)\s]+\)").unwrap());
    if link_re.is_match(plain) {
        score += 2;
    }
    let table_sep =
        MD_TABLE_SEP_RE.get_or_init(|| Regex::new(r"(?m)^\|?[\s:-]+\|[\s|:-]+$").unwrap());
    if table_sep.is_match(plain) {
        score += 3;
    }

    // Multiple Markdown bullet lines (`- item`) or blockquotes (`> quote`) never come from
    // browser drag-select `text/plain` (browsers omit `- ` and `> ` markers).
    let bullet_re = MD_BULLET_RE.get_or_init(|| Regex::new(r"(?m)^\s{0,4}[-*+]\s+\S").unwrap());
    let bullet_count = bullet_re.find_iter(plain).take(2).count();
    if bullet_count >= 2 {
        score += 2;
    } else if bullet_count == 1 {
        score += 1;
    }
    let quote_re = MD_QUOTE_RE.get_or_init(|| Regex::new(r"(?m)^>\s+\S").unwrap());
    if quote_re.is_match(plain) {
        score += 2;
    }
    let inline_code_re =
        MD_INLINE_CODE_RE.get_or_init(|| Regex::new(r"`[^`\n]{1,60}`").unwrap());
    if inline_code_re.is_match(plain) {
        score += 1;
    }

    // ATX headings: if HTML contains `<pre`, a bare single `# comment` line could be Python/Bash
    // code from a drag-selection. Only award full points for `##+` headings or when HTML has no `<pre`.
    let heading_re = MD_HEADING_RE.get_or_init(|| Regex::new(r"(?m)^(#{1,6})\s+\S").unwrap());
    let html_has_pre = html.to_ascii_lowercase().contains("<pre");
    let mut best_heading_score = 0u32;
    for cap in heading_re.captures_iter(plain) {
        let hashes = cap[1].len();
        if hashes >= 2 || !html_has_pre {
            best_heading_score = 2;
            break;
        }
        best_heading_score = best_heading_score.max(1);
    }
    score += best_heading_score;

    score >= 2
}

fn has_rich_semantic_html(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    has_rendered_math_dom(html)
        || lower.contains("<table")
        || lower.contains("<h1")
        || lower.contains("<h2")
        || lower.contains("<h3")
        || lower.contains("<h4")
        || lower.contains("<h5")
        || lower.contains("<h6")
        || lower.contains("<pre")
        || lower.contains("<strong")
        || lower.contains("<ol")
        || lower.contains("<ul")
        || lower.contains("<blockquote")
        || lower.contains("<a ")
        || lower.contains("font-weight: 700")
        || lower.contains("font-weight:700")
        || lower.contains("font-weight: bold")
        || lower.contains("font-weight:bold")
}

fn html_to_clean_markdown(html: &str, stats: &mut CleanStats) -> String {
    static MATHJAX_SCRIPT_RE: OnceLock<Regex> = OnceLock::new();
    static UI_CHROME_RE: OnceLock<Regex> = OnceLock::new();
    static NON_MATH_SCRIPT_RE: OnceLock<Regex> = OnceLock::new();
    static TABLE_RE: OnceLock<Regex> = OnceLock::new();
    static PRE_CODE_RE: OnceLock<Regex> = OnceLock::new();
    static LANG_CLASS_RE: OnceLock<Regex> = OnceLock::new();
    static OL_RE: OnceLock<Regex> = OnceLock::new();
    static LI_RE: OnceLock<Regex> = OnceLock::new();
    static BLOCKQUOTE_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_H_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_A_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_STRONG_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_EM_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_DEL_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_CODE_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_SUP_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_SUB_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_U_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_P_CLOSE_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_BR_RE: OnceLock<Regex> = OnceLock::new();
    static OTHER_TAG_RE: OnceLock<Regex> = OnceLock::new();

    // 1. Extract & protect KaTeX / MathJax / data-math blocks into placeholders so later
    //    `<[^>]+>` stripping and entity decoding NEVER corrupt `<` / `>` / `&` inside LaTeX.
    let mut saved_math_blocks: Vec<String> = Vec::new();
    let mut s = replace_balanced_katex_containers(html, stats, &mut saved_math_blocks);
    s = replace_balanced_mjx_containers(&s, stats, &mut saved_math_blocks);

    // 2. Replace MathJax v2 <script type="math/tex"> (single or double quotes)
    let mathjax_script = MATHJAX_SCRIPT_RE.get_or_init(|| {
        Regex::new(r#"(?is)<script[^>]*type=["']math/tex(?:;\s*mode=display)?["'][^>]*>(.*?)</script>"#)
            .unwrap()
    });
    s = mathjax_script
        .replace_all(&s, |caps: &regex::Captures| {
            stats.extracted_katex_nodes += 1;
            let full = &caps[0];
            let tex = decode_html_entities(caps[1].trim());
            let rendered = if full.contains("mode=display") {
                format!("\n$$\n{tex}\n$$\n")
            } else {
                format!("${tex}$")
            };
            let idx = saved_math_blocks.len();
            saved_math_blocks.push(rendered);
            format!("__LMDOC_MATH_BLOCK_{idx}__")
        })
        .into_owned();

    // 3. Replace Gemini App/Web / AI Studio / Doubao / Qwen / Zhihu / Feishu / Quill
    //    math containers (`data-math`, `data-latex`, `data-formula`, `data-tex`,
    //    `data-custom-copy-text`, `<math-inline>`, `<math-block>`, `<ms-katex>`, `.ql-formula`).
    s = replace_balanced_math_attr_any_tag(&s, stats, &mut saved_math_blocks);

    // 3b. Recover standalone `<math ...>...</math>` (e.g. Gemini App / iOS-macOS Handoff / Safari
    //     MathML without KaTeX wrapper, or where `<annotation>` was stripped by OS pasteboard).
    s = replace_standalone_mathml(&s, stats, &mut saved_math_blocks);

    // 4. Strip web UI chrome (<button>, <svg>, <style>, <nav>, <aside>, <footer>, <header>, <form>, non-math <script>)
    let ui_chrome = UI_CHROME_RE.get_or_init(|| {
        Regex::new(r"(?is)<(?:button|svg|style)\b[^>]*>.*?</(?:button|svg|style)>").unwrap()
    });
    s = ui_chrome.replace_all(&s, "").into_owned();

    static CHROME_BLOCKS_RE: OnceLock<[Regex; 5]> = OnceLock::new();
    let chrome_blocks = CHROME_BLOCKS_RE.get_or_init(|| {
        [
            Regex::new(r"(?is)<nav\b[^>]*>.*?</nav>").unwrap(),
            Regex::new(r"(?is)<aside\b[^>]*>.*?</aside>").unwrap(),
            Regex::new(r"(?is)<footer\b[^>]*>.*?</footer>").unwrap(),
            Regex::new(r"(?is)<header\b[^>]*>.*?</header>").unwrap(),
            Regex::new(r"(?is)<form\b[^>]*>.*?</form>").unwrap(),
        ]
    });
    for re in chrome_blocks {
        s = re.replace_all(&s, "").into_owned();
    }

    let non_math_script =
        NON_MATH_SCRIPT_RE.get_or_init(|| Regex::new(r"(?is)<script\b[^>]*>.*?</script>").unwrap());
    s = non_math_script.replace_all(&s, "").into_owned();

    // 5. Protect <table>...</table> blocks verbatim for Stage 4 HTML table parser
    let mut saved_tables: Vec<String> = Vec::new();
    let table_re = TABLE_RE.get_or_init(|| Regex::new(r"(?is)<table\b[^>]*>.*?</table>").unwrap());
    s = table_re
        .replace_all(&s, |caps: &regex::Captures| {
            let idx = saved_tables.len();
            saved_tables.push(caps[0].to_string());
            format!("\n__LMDOC_HTML_TABLE_{idx}__\n")
        })
        .into_owned();

    // 6. Protect <pre>...<code>...</code>...</pre> code blocks BEFORE inline <code> conversion
    //    - Convert <br> and block line wrappers (</div>, </p>, </li>, </tr>) to newlines BEFORE stripping
    //      tags so VS Code / Monaco / Shiki / Notion / Feishu line-wrapped code never collapses to 1 line.
    //    - Choose fence length > max contiguous backticks in code so nested ``` never breaks the fence.
    let mut saved_code_blocks: Vec<String> = Vec::new();
    let pre_code = PRE_CODE_RE
        .get_or_init(|| Regex::new(r"(?is)<pre\b([^>]*)>(.*?)</pre>").unwrap());
    let lang_class = LANG_CLASS_RE
        .get_or_init(|| Regex::new(r#"(?i)(?:language-|lang-)([a-z0-9_+#.-]+)"#).unwrap());
    let other_tag = OTHER_TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    static PRE_BR_RE: OnceLock<Regex> = OnceLock::new();
    static PRE_LINE_END_RE: OnceLock<Regex> = OnceLock::new();
    let pre_br = PRE_BR_RE.get_or_init(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
    let pre_line_end =
        PRE_LINE_END_RE.get_or_init(|| Regex::new(r"(?i)</(?:div|p|li|tr)>([^\n])").unwrap());

    s = pre_code
        .replace_all(&s, |caps: &regex::Captures| {
            let pre_attrs = &caps[1];
            let inner = &caps[2];
            let lang = lang_class
                .captures(inner)
                .or_else(|| lang_class.captures(pre_attrs))
                .map(|c| c[1].to_string())
                .unwrap_or_default();
            let with_br = pre_br.replace_all(inner, "\n");
            let with_lines = pre_line_end.replace_all(&with_br, "\n$1");
            let raw_code = decode_html_entities(&other_tag.replace_all(&with_lines, ""));
            let body = raw_code.trim_end_matches('\n');
            let mut max_ticks = 0usize;
            let mut run = 0usize;
            for b in body.bytes() {
                if b == b'`' {
                    run += 1;
                    if run > max_ticks {
                        max_ticks = run;
                    }
                } else {
                    run = 0;
                }
            }
            let fence = "`".repeat(max_ticks.max(2) + 1);
            let idx = saved_code_blocks.len();
            saved_code_blocks.push(format!("{fence}{lang}\n{body}\n{fence}"));
            format!("\n__LMDOC_CODE_BLOCK_{idx}__\n")
        })
        .into_owned();

    // 7. Convert semantic HTML blocks & inline marks to Markdown
    static HEADING_NL_RE: OnceLock<Regex> = OnceLock::new();
    let heading_nl = HEADING_NL_RE.get_or_init(|| Regex::new(r"\s*[\r\n]+\s*").unwrap());
    let tag_h = TAG_H_RE.get_or_init(|| Regex::new(r"(?is)<h([1-6])[^>]*>(.*?)</h[1-6]>").unwrap());
    s = tag_h
        .replace_all(&s, |caps: &regex::Captures| {
            let lvl: usize = caps[1].parse::<usize>().unwrap_or(1).min(4);
            let collapsed = heading_nl.replace_all(caps[2].trim(), " ");
            format!("\n{} {}\n", "#".repeat(lvl), collapsed.trim())
        })
        .into_owned();

    static BQ_BREAK_RE: OnceLock<Regex> = OnceLock::new();
    let bq_break = BQ_BREAK_RE
        .get_or_init(|| Regex::new(r"(?i)(?:<br\s*/?>|</(?:p|div)>\s*(?:<p\b[^>]*>|<div\b[^>]*>)?)").unwrap());
    let tag_blockquote = BLOCKQUOTE_RE
        .get_or_init(|| Regex::new(r"(?is)<blockquote\b[^>]*>(.*?)</blockquote>").unwrap());
    s = tag_blockquote
        .replace_all(&s, |caps: &regex::Captures| {
            let normalized = bq_break.replace_all(caps[1].trim(), "\n");
            let quoted: Vec<String> = normalized
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .map(|l| format!("> {l}"))
                .collect();
            if quoted.is_empty() {
                String::new()
            } else {
                format!("\n{}\n", quoted.join("\n"))
            }
        })
        .into_owned();

    let tag_a = TAG_A_RE.get_or_init(|| {
        Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a>"#).unwrap()
    });
    s = tag_a
        .replace_all(&s, |caps: &regex::Captures| {
            let href = caps[1].trim();
            let raw_label = caps[2].trim();
            let plain_label = other_tag.replace_all(raw_label, "");
            let clean_label = plain_label.trim();
            // Drop empty/permalink anchor icons (`#`, `¶`, `§`) commonly injected inside web headings
            if clean_label.is_empty()
                || (href.starts_with('#') && matches!(clean_label, "#" | "¶" | "§" | "🔗"))
            {
                return String::new();
            }
            if href.to_ascii_lowercase().starts_with("javascript:") {
                return raw_label.to_string();
            }
            format!("[{raw_label}]({href})")
        })
        .into_owned();

    // Convert inline <code> BEFORE <strong>/<em>/<del>/<mark> so nested <code><strong>X</strong></code>
    // hoists formatting outside backticks (`**`X`**`) instead of leaking literal `**` inside code.
    static INNER_STRONG_RE: OnceLock<Regex> = OnceLock::new();
    static INNER_EM_RE: OnceLock<Regex> = OnceLock::new();
    let inner_strong = INNER_STRONG_RE
        .get_or_init(|| Regex::new(r"(?is)^\s*<(?:strong|b)\b[^>]*>(.*)</(?:strong|b)>\s*$").unwrap());
    let inner_em = INNER_EM_RE
        .get_or_init(|| Regex::new(r"(?is)^\s*<(?:em|i)\b[^>]*>(.*)</(?:em|i)>\s*$").unwrap());
    let tag_code =
        TAG_CODE_RE.get_or_init(|| Regex::new(r"(?is)<code\b[^>]*>(.*?)</code>").unwrap());
    s = tag_code
        .replace_all(&s, |caps: &regex::Captures| {
            let raw = &caps[1];
            let (wrap_bold, raw) = if let Some(c) = inner_strong.captures(raw) {
                (true, c[1].to_string())
            } else {
                (false, raw.to_string())
            };
            let (wrap_em, raw) = if let Some(c) = inner_em.captures(&raw) {
                (true, c[1].to_string())
            } else {
                (false, raw)
            };
            let stripped = other_tag.replace_all(&raw, "");
            let mut out = if stripped.contains('`') {
                format!("`` {stripped} ``")
            } else {
                format!("`{stripped}`")
            };
            if wrap_em {
                out = format!("*{out}*");
            }
            if wrap_bold {
                out = format!("**{out}**");
            }
            out
        })
        .into_owned();

    let tag_strong = TAG_STRONG_RE
        .get_or_init(|| Regex::new(r"(?is)<(?:strong|b)\b[^>]*>(.*?)</(?:strong|b)>").unwrap());
    s = tag_strong
        .replace_all(&s, |caps: &regex::Captures| wrap_inline_delim(&caps[1], "**")).into_owned();

    let tag_em =
        TAG_EM_RE.get_or_init(|| Regex::new(r"(?is)<(?:em|i)\b[^>]*>(.*?)</(?:em|i)>").unwrap());
    s = tag_em
        .replace_all(&s, |caps: &regex::Captures| wrap_inline_delim(&caps[1], "*")).into_owned();

    // Native apps / Apple NSAttributedString / Google Docs / Feishu / Word inline-style marks:
    // handle multi-property spans (e.g. bold + italic + underline) in a single pass so no style is dropped.
    static STYLE_SPAN_RE: OnceLock<Regex> = OnceLock::new();
    static FONT_WEIGHT_RE: OnceLock<Regex> = OnceLock::new();
    let style_span = STYLE_SPAN_RE.get_or_init(|| {
        Regex::new(r#"(?is)<span\b[^>]*style=["']([^"']+)["'][^>]*>([^<]+)</span>"#).unwrap()
    });
    let font_weight_re = FONT_WEIGHT_RE
        .get_or_init(|| Regex::new(r"(?i)font-weight\s*:\s*(?:bold|[6-9]00)").unwrap());
    s = style_span
        .replace_all(&s, |caps: &regex::Captures| {
            let style = &caps[1];
            let raw = &caps[2];
            let style_lower = style.to_ascii_lowercase();
            let is_bold = font_weight_re.is_match(style);
            let is_italic = style_lower.contains("font-style") && style_lower.contains("italic");
            let has_td = style_lower.contains("text-decoration");
            let is_strike = has_td && style_lower.contains("line-through");
            let is_underline = has_td && style_lower.contains("underline");
            if !is_bold && !is_italic && !is_strike && !is_underline {
                return caps[0].to_string();
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return raw.to_string();
            }
            let lead = &raw[..raw.len() - raw.trim_start().len()];
            let trail = &raw[raw.trim_end().len()..];
            let mut inner = trimmed.to_string();
            if is_underline {
                inner = format!("<u>{inner}</u>");
            }
            if is_strike {
                inner = format!("~~{inner}~~");
            }
            match (is_bold, is_italic) {
                (true, true) => inner = format!("***{inner}***"),
                (true, false) => inner = format!("**{inner}**"),
                (false, true) => inner = format!("*{inner}*"),
                (false, false) => {}
            }
            format!("{lead}{inner}{trail}")
        })
        .into_owned();

    let tag_del = TAG_DEL_RE
        .get_or_init(|| Regex::new(r"(?is)<(?:del|s|strike)\b[^>]*>(.*?)</(?:del|s|strike)>").unwrap());
    s = tag_del
        .replace_all(&s, |caps: &regex::Captures| wrap_inline_delim(&caps[1], "~~")).into_owned();

    static TAG_MARK_RE: OnceLock<Regex> = OnceLock::new();
    let tag_mark =
        TAG_MARK_RE.get_or_init(|| Regex::new(r"(?is)<mark\b[^>]*>(.*?)</mark>").unwrap());
    s = tag_mark
        .replace_all(&s, |caps: &regex::Captures| wrap_inline_delim(&caps[1], "==")).into_owned();

    static TAG_IMG_RE: OnceLock<Regex> = OnceLock::new();
    let tag_img = TAG_IMG_RE.get_or_init(|| Regex::new(r"(?is)<img\b[^>]*/?>").unwrap());
    static IMG_SRC_RE: OnceLock<Regex> = OnceLock::new();
    let img_src = IMG_SRC_RE
        .get_or_init(|| Regex::new(r#"(?i)\bsrc\s*=\s*["']([^"']+)["']"#).unwrap());
    static IMG_LAZY_SRC_RE: OnceLock<Regex> = OnceLock::new();
    let img_lazy_src = IMG_LAZY_SRC_RE.get_or_init(|| {
        Regex::new(r#"(?i)\b(?:data-src|data-original|data-actualsrc)\s*=\s*["']([^"']+)["']"#)
            .unwrap()
    });
    static IMG_ALT_RE: OnceLock<Regex> = OnceLock::new();
    let img_alt = IMG_ALT_RE.get_or_init(|| Regex::new(r#"(?i)\balt\s*=\s*["']([^"']*)["']"#).unwrap());
    s = tag_img
        .replace_all(&s, |caps: &regex::Captures| {
            let tag = &caps[0];
            let tag_lower = tag.to_ascii_lowercase();
            let alt = img_alt
                .captures(tag)
                .map(|c| decode_html_entities(c[1].trim()))
                .unwrap_or_default();
            // Recover Zhihu (`data-eeimg` / `ztext-math` / `zhihu.com/equation`) and Wikipedia
            // (`mwe-math-fallback-image`) rendered math <img> tags directly into LaTeX
            let is_math_img = !alt.is_empty()
                && (tag_lower.contains("ztext-math")
                    || tag_lower.contains("data-eeimg")
                    || tag_lower.contains("mwe-math-fallback-image")
                    || tag_lower.contains("zhihu.com/equation"));
            if is_math_img {
                let mut tex = alt.trim().to_string();
                let is_display = tag_lower.contains("mwe-math-fallback-image-display")
                    || tex.ends_with(r"\\");
                if tex.ends_with(r"\\") {
                    tex = tex.trim_end_matches(r"\\").trim().to_string();
                }
                if !tex.is_empty() {
                    stats.extracted_katex_nodes += 1;
                    let rendered = if is_display {
                        format!("\n$$\n{tex}\n$$\n")
                    } else {
                        format!("${tex}$")
                    };
                    let idx = saved_math_blocks.len();
                    saved_math_blocks.push(rendered);
                    return format!("__LMDOC_MATH_BLOCK_{idx}__");
                }
            }
            let primary = img_src
                .captures(tag)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim())
                .unwrap_or("");
            let src = if primary.is_empty() || primary.starts_with("data:image/svg+xml") {
                img_lazy_src
                    .captures(tag)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().trim())
                    .unwrap_or("")
            } else {
                primary
            };
            if src.is_empty() || src.starts_with("data:image/svg+xml") {
                return String::new();
            }
            format!("\n![{alt}]({src})\n")
        })
        .into_owned();

    // Preserve <sup>, <sub>, <u> (including attributed tags like <sup class="fn">) for Stage 4
    let sup_o = TAG_SUP_OPEN_RE.get_or_init(|| Regex::new(r"(?i)<sup\b[^>]*>").unwrap());
    let sub_o = TAG_SUB_OPEN_RE.get_or_init(|| Regex::new(r"(?i)<sub\b[^>]*>").unwrap());
    let u_o = TAG_U_OPEN_RE.get_or_init(|| Regex::new(r"(?i)<u\b[^>]*>").unwrap());
    s = sup_o.replace_all(&s, "__LMDOC_SUP_O__").into_owned();
    s = sub_o.replace_all(&s, "__LMDOC_SUB_O__").into_owned();
    s = u_o.replace_all(&s, "__LMDOC_U_O__").into_owned();
    s = s
        .replace("</sup>", "__LMDOC_SUP_C__")
        .replace("</SUP>", "__LMDOC_SUP_C__")
        .replace("</sub>", "__LMDOC_SUB_C__")
        .replace("</SUB>", "__LMDOC_SUB_C__")
        .replace("</u>", "__LMDOC_U_C__")
        .replace("</U>", "__LMDOC_U_C__");

    // Horizontal rules <hr> -> Markdown thematic break
    static TAG_HR_RE: OnceLock<Regex> = OnceLock::new();
    let tag_hr = TAG_HR_RE.get_or_init(|| Regex::new(r"(?i)<hr\b[^>]*/?>").unwrap());
    s = tag_hr.replace_all(&s, "\n---\n").into_owned();

    // Definition lists <dl><dt>Term</dt><dd>Definition</dd></dl> -> Markdown `Term\n: Definition`
    if s.contains("<dt") || s.contains("<DT") || s.contains("<dd") || s.contains("<DD") {
        static TAG_DT_RE: OnceLock<Regex> = OnceLock::new();
        static TAG_DD_RE: OnceLock<Regex> = OnceLock::new();
        static TAG_DL_RE: OnceLock<Regex> = OnceLock::new();
        let dt_re = TAG_DT_RE.get_or_init(|| Regex::new(r"(?is)<dt\b[^>]*>(.*?)</dt>").unwrap());
        let dd_re = TAG_DD_RE.get_or_init(|| Regex::new(r"(?is)<dd\b[^>]*>(.*?)</dd>").unwrap());
        let dl_re = TAG_DL_RE.get_or_init(|| Regex::new(r"(?i)</?dl\b[^>]*>").unwrap());
        s = dt_re
            .replace_all(&s, |c: &regex::Captures| {
                let t = c[1].split_whitespace().collect::<Vec<_>>().join(" ");
                if t.is_empty() { String::new() } else { format!("\n\n{t}\n") }
            })
            .into_owned();
        s = dd_re
            .replace_all(&s, |c: &regex::Captures| {
                let d = c[1].split_whitespace().collect::<Vec<_>>().join(" ");
                if d.is_empty() { String::new() } else { format!(": {d}\n") }
            })
            .into_owned();
        s = dl_re.replace_all(&s, "\n").into_owned();
    }

    // Convert nested & flat <ol>/<ul>/<li> lists with 2-space indentation per nesting level
    s = convert_html_lists_to_markdown(&s);
    let _ = (&OL_RE, &LI_RE);

    let tag_br = TAG_BR_RE.get_or_init(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
    s = tag_br.replace_all(&s, "\n").into_owned();

    let tag_p_close =
        TAG_P_CLOSE_RE.get_or_init(|| Regex::new(r"(?i)</(?:p|div|section|article)>").unwrap());
    s = tag_p_close.replace_all(&s, "\n\n").into_owned();

    s = other_tag.replace_all(&s, "").into_owned();
    s = decode_html_entities(&s);

    s = s
        .replace("__LMDOC_SUP_O__", "<sup>")
        .replace("__LMDOC_SUP_C__", "</sup>")
        .replace("__LMDOC_SUB_O__", "<sub>")
        .replace("__LMDOC_SUB_C__", "</sub>")
        .replace("__LMDOC_U_O__", "<u>")
        .replace("__LMDOC_U_C__", "</u>");

    // Restore HTML tables FIRST so any math/code placeholders inside <td>/<th> get expanded next
    for (idx, tbl) in saved_tables.into_iter().enumerate() {
        s = s.replace(&format!("__LMDOC_HTML_TABLE_{idx}__"), &tbl);
    }
    for (idx, math) in saved_math_blocks.into_iter().enumerate() {
        s = s.replace(&format!("__LMDOC_MATH_BLOCK_{idx}__"), &math);
    }
    for (idx, code) in saved_code_blocks.into_iter().enumerate() {
        s = s.replace(&format!("__LMDOC_CODE_BLOCK_{idx}__"), &code);
    }

    s
}

/// Converts HTML `<ol>` / `<ul>` / `<li>` trees into properly indented Markdown lists,
/// preserving nested list hierarchy and avoiding blank-line breaks caused by `<li><p>...</p></li>`.
fn convert_html_lists_to_markdown(html: &str) -> String {
    let converted = convert_list_containers_recursive(html, 0);
    // Fallback for orphan `<li>...</li>` fragments (e.g. partial browser drag-selections)
    static ORPHAN_LI_RE: OnceLock<Regex> = OnceLock::new();
    let li_re = ORPHAN_LI_RE.get_or_init(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
    li_re
        .replace_all(&converted, |caps: &regex::Captures| {
            format!("\n- {}", clean_li_inner_paragraphs(&caps[1]))
        })
        .into_owned()
}

fn convert_list_containers_recursive(html: &str, depth: usize) -> String {
    if depth > 8 {
        return html.to_string();
    }
    static LIST_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    let open_re = LIST_OPEN_RE.get_or_init(|| Regex::new(r"(?i)<(ol|ul)\b[^>]*>").unwrap());

    let html_lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;

    while let Some(caps) = open_re.captures(&html[cursor..]) {
        let m = caps.get(0).unwrap();
        let tag = caps[1].to_ascii_lowercase();
        let start = cursor + m.start();
        let open_end = cursor + m.end();

        if let Some(end) = find_balanced_tag_end(&html_lower, &tag, open_end) {
            out.push_str(&html[cursor..start]);
            let close_len = tag.len() + 3; // </ol> or </ul>
            let inner = &html[open_end..end - close_len];
            let rendered = render_list_items(inner, tag == "ol", depth);
            out.push_str(&rendered);
            cursor = end;
            continue;
        }
        out.push_str(&html[cursor..open_end]);
        cursor = open_end;
    }
    out.push_str(&html[cursor..]);
    out
}

fn render_list_items(list_inner: &str, ordered: bool, depth: usize) -> String {
    static LI_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    let li_open_re = LI_OPEN_RE.get_or_init(|| Regex::new(r"(?i)<li\b[^>]*>").unwrap());

    let lower = list_inner.to_ascii_lowercase();
    let indent = "  ".repeat(depth);
    let mut out = String::new();
    let mut cursor = 0usize;
    let mut idx = 0usize;

    while let Some(m) = li_open_re.find(&list_inner[cursor..]) {
        let open_end = cursor + m.end();
        if let Some(end) = find_balanced_tag_end(&lower, "li", open_end) {
            idx += 1;
            let item_inner = &list_inner[open_end..end - 5]; // strip </li>
            let with_children = convert_list_containers_recursive(item_inner, depth + 1);
            let cleaned = clean_li_inner_paragraphs(&with_children);
            let mut lines_iter = cleaned.lines().filter(|l| !l.trim().is_empty());
            if let Some(first_line) = lines_iter.next() {
                if ordered {
                    out.push_str(&format!("\n{indent}{idx}. {}", first_line.trim()));
                } else {
                    out.push_str(&format!("\n{indent}- {}", first_line.trim()));
                }
                for rest_line in lines_iter {
                    out.push('\n');
                    out.push_str(rest_line);
                }
            }
            cursor = end;
            continue;
        }
        cursor = open_end;
    }

    if depth == 0 {
        out.push('\n');
    }
    out
}

fn clean_li_inner_paragraphs(raw: &str) -> String {
    static P_JOIN_RE: OnceLock<Regex> = OnceLock::new();
    static P_TAG_RE: OnceLock<Regex> = OnceLock::new();
    let p_join = P_JOIN_RE.get_or_init(|| Regex::new(r"(?i)</p>\s*<p\b[^>]*>").unwrap());
    let p_tag = P_TAG_RE.get_or_init(|| Regex::new(r"(?i)</?p\b[^>]*>").unwrap());
    let s = p_join.replace_all(raw, "<br>");
    p_tag.replace_all(&s, "").trim().to_string()
}

/// Scans for `<div class="...katex-display...">` and `<span class="...katex...">` with proper
/// nested tag balancing, extracting `<annotation encoding="application/x-tex">...</annotation>`
/// into protected placeholders so later HTML stripping never corrupts `<` / `>` inside LaTeX.
fn replace_balanced_katex_containers(
    html: &str,
    stats: &mut CleanStats,
    saved_math: &mut Vec<String>,
) -> String {
    static OPEN_KATEX_DIV_RE: OnceLock<Regex> = OnceLock::new();
    static OPEN_KATEX_SPAN_RE: OnceLock<Regex> = OnceLock::new();
    static ANNOTATION_RE: OnceLock<Regex> = OnceLock::new();

    let div_re = OPEN_KATEX_DIV_RE.get_or_init(|| {
        Regex::new(r#"(?i)<div\b[^>]*class=["'][^"']*katex-display[^"']*["'][^>]*>"#).unwrap()
    });
    let span_re = OPEN_KATEX_SPAN_RE.get_or_init(|| {
        Regex::new(r#"(?i)<span\b[^>]*class=["'][^"']*katex[^"']*["'][^>]*>"#).unwrap()
    });
    let ann_re = ANNOTATION_RE.get_or_init(|| {
        Regex::new(r#"(?is)<annotation[^>]*encoding=["']application/x-tex["'][^>]*>(.*?)</annotation>"#)
            .unwrap()
    });

    let pass1 = replace_katex_with_tag(html, "div", div_re, ann_re, true, stats, saved_math);
    replace_katex_with_tag(&pass1, "span", span_re, ann_re, false, stats, saved_math)
}

fn replace_katex_with_tag(
    html: &str,
    tag: &str,
    open_re: &Regex,
    ann_re: &Regex,
    force_display: bool,
    stats: &mut CleanStats,
    saved_math: &mut Vec<String>,
) -> String {
    let html_lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;

    while let Some(m) = open_re.find(&html[cursor..]) {
        let start = cursor + m.start();
        let open_end = cursor + m.end();
        let is_display = force_display || html_lower[start..open_end].contains("katex-display");

        if let Some(tag_end) = find_balanced_tag_end(&html_lower, tag, open_end) {
            let block = &html[start..tag_end];
            let extracted = ann_re
                .captures(block)
                .map(|cap| decode_html_entities(cap[1].trim()))
                .or_else(|| extract_mathml_fallback_from_block(block));
            if let Some(tex) = extracted.filter(|t| !t.trim().is_empty()) {
                out.push_str(&html[cursor..start]);
                stats.extracted_katex_nodes += 1;
                let rendered = if is_display {
                    format!("\n$$\n{tex}\n$$\n")
                } else {
                    format!("${tex}$")
                };
                let idx = saved_math.len();
                saved_math.push(rendered);
                out.push_str(&format!("__LMDOC_MATH_BLOCK_{idx}__"));
                cursor = tag_end;
                continue;
            }
        }

        out.push_str(&html[cursor..open_end]);
        cursor = open_end;
    }

    out.push_str(&html[cursor..]);
    out
}

/// Scans for MathJax v3 `<mjx-container ...>...</mjx-container>` blocks carrying
/// `<annotation encoding="application/x-tex">` and stores them in protected placeholders.
fn replace_balanced_mjx_containers(
    html: &str,
    stats: &mut CleanStats,
    saved_math: &mut Vec<String>,
) -> String {
    static OPEN_MJX_RE: OnceLock<Regex> = OnceLock::new();
    static ANN_RE: OnceLock<Regex> = OnceLock::new();
    let open_re = OPEN_MJX_RE.get_or_init(|| Regex::new(r"(?i)<mjx-container\b[^>]*>").unwrap());
    let ann_re = ANN_RE.get_or_init(|| {
        Regex::new(r#"(?is)<annotation[^>]*encoding=["']application/x-tex["'][^>]*>(.*?)</annotation>"#)
            .unwrap()
    });

    if !html.contains("mjx-container") && !html.contains("MJX-CONTAINER") {
        return html.to_string();
    }
    let html_lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;
    while let Some(m) = open_re.find(&html[cursor..]) {
        let start = cursor + m.start();
        let open_end = cursor + m.end();
        let open_tag_lower = &html_lower[start..open_end];
        let is_display = open_tag_lower.contains("display=\"true\"")
            || open_tag_lower.contains("display='true'");
        if let Some(end) = find_balanced_tag_end(&html_lower, "mjx-container", open_end) {
            let block = &html[start..end];
            if let Some(cap) = ann_re.captures(block) {
                out.push_str(&html[cursor..start]);
                let tex = decode_html_entities(cap[1].trim());
                stats.extracted_katex_nodes += 1;
                let rendered = if is_display {
                    format!("\n$$\n{tex}\n$$\n")
                } else {
                    format!("${tex}$")
                };
                let idx = saved_math.len();
                saved_math.push(rendered);
                out.push_str(&format!("__LMDOC_MATH_BLOCK_{idx}__"));
                cursor = end;
                continue;
            }
        }
        out.push_str(&html[cursor..open_end]);
        cursor = open_end;
    }
    out.push_str(&html[cursor..]);
    out
}

/// Scans for any HTML element (including custom elements `<math-inline>`, `<math-block>`,
/// `<ms-katex>`, `<div>`, `<span>`, `<p>`) carrying `data-math`, `data-latex`, `data-formula`,
/// `data-tex`, `data-custom-copy-text`, or Quill `.ql-formula[data-value]`.
fn replace_balanced_math_attr_any_tag(
    html: &str,
    stats: &mut CleanStats,
    saved_math: &mut Vec<String>,
) -> String {
    static GENERIC_MATH_ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static QUILL_FORMULA_RE: OnceLock<Regex> = OnceLock::new();
    let attr_re = GENERIC_MATH_ATTR_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)<([a-z][a-z0-9-]*)\b([^>]*?\b(?:data-math|data-latex|data-formula|data-tex|data-custom-copy-text)\s*=\s*(?:"([^"]+)"|'([^']+)')[^>]*)>"#,
        )
        .unwrap()
    });
    let quill_re = QUILL_FORMULA_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)<([a-z][a-z0-9-]*)\b([^>]*?\bclass=["'][^"']*ql-formula[^"']*["'][^>]*?\bdata-value\s*=\s*(?:"([^"]+)"|'([^']+)')[^>]*)>"#,
        )
        .unwrap()
    });

    let pass1 = replace_math_attr_with_regex(html, attr_re, stats, saved_math);
    replace_math_attr_with_regex(&pass1, quill_re, stats, saved_math)
}

fn replace_math_attr_with_regex(
    html: &str,
    open_re: &Regex,
    stats: &mut CleanStats,
    saved_math: &mut Vec<String>,
) -> String {
    let html_lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;

    while let Some(caps) = open_re.captures(&html[cursor..]) {
        let full = caps.get(0).unwrap();
        let start = cursor + full.start();
        let open_end = cursor + full.end();
        let tag = caps[1].to_ascii_lowercase();
        let attrs_lower = caps[2].to_ascii_lowercase();
        let raw_tex = caps.get(3).or_else(|| caps.get(4)).map(|m| m.as_str()).unwrap_or("");
        let mut tex = decode_html_entities(raw_tex.trim());
        let mut force_block = false;
        if ((tex.starts_with("$$") && tex.ends_with("$$"))
            || (tex.starts_with(r"\[") && tex.ends_with(r"\]")))
            && tex.len() > 4
        {
            tex = tex[2..tex.len() - 2].trim().to_string();
            force_block = true;
        } else if tex.starts_with(r"\(") && tex.ends_with(r"\)") && tex.len() > 4 {
            tex = tex[2..tex.len() - 2].trim().to_string();
        } else if tex.starts_with('$') && tex.ends_with('$') && tex.len() > 2 && !tex.starts_with("$$") {
            tex = tex[1..tex.len() - 1].trim().to_string();
        }
        if tex.is_empty() {
            out.push_str(&html[cursor..open_end]);
            cursor = open_end;
            continue;
        }

        let is_block = force_block
            || matches!(tag.as_str(), "div" | "p" | "math-block" | "section")
            || attrs_lower.contains("display")
            || attrs_lower.contains("math-block");
        let is_self_closing = full.as_str().trim_end().ends_with("/>");
        let end_opt = if is_self_closing {
            Some(open_end)
        } else {
            find_balanced_tag_end(&html_lower, &tag, open_end)
        };

        if let Some(end) = end_opt {
            out.push_str(&html[cursor..start]);
            stats.extracted_katex_nodes += 1;
            let rendered = if is_block {
                format!("\n$$\n{tex}\n$$\n")
            } else {
                format!("${tex}$")
            };
            let idx = saved_math.len();
            saved_math.push(rendered);
            out.push_str(&format!("__LMDOC_MATH_BLOCK_{idx}__"));
            cursor = end;
        } else {
            out.push_str(&html[cursor..open_end]);
            cursor = open_end;
        }
    }

    out.push_str(&html[cursor..]);
    out
}

/// Recovers standalone `<math ...>...</math>` elements (e.g. Gemini App, Apple WebView,
/// Safari/iOS Handoff) via `<annotation>`, `alttext`, or compact MathML-to-LaTeX conversion.
fn replace_standalone_mathml(
    html: &str,
    stats: &mut CleanStats,
    saved_math: &mut Vec<String>,
) -> String {
    let html_lower = html.to_ascii_lowercase();
    if !html_lower.contains("<math") {
        return html.to_string();
    }
    static OPEN_MATH_RE: OnceLock<Regex> = OnceLock::new();
    static ANN_RE: OnceLock<Regex> = OnceLock::new();
    static ALTTEXT_RE: OnceLock<Regex> = OnceLock::new();
    let open_re = OPEN_MATH_RE.get_or_init(|| Regex::new(r"(?i)<math\b[^>]*>").unwrap());
    let ann_re = ANN_RE.get_or_init(|| {
        Regex::new(r#"(?is)<annotation[^>]*encoding=["'](?:application/x-tex|math/tex)["'][^>]*>(.*?)</annotation>"#)
            .unwrap()
    });
    let alt_re = ALTTEXT_RE.get_or_init(|| {
        Regex::new(r#"(?i)\balttext\s*=\s*(?:"([^"]+)"|'([^']+)')"#).unwrap()
    });

    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;
    while let Some(m) = open_re.find(&html[cursor..]) {
        let start = cursor + m.start();
        let open_end = cursor + m.end();
        let open_tag = &html[start..open_end];
        let open_lower = &html_lower[start..open_end];
        let is_display = open_lower.contains("display=\"block\"")
            || open_lower.contains("display='block'");

        if let Some(end) = find_balanced_tag_end(&html_lower, "math", open_end) {
            let block = &html[start..end];
            let tex = ann_re
                .captures(block)
                .map(|c| decode_html_entities(c[1].trim()))
                .or_else(|| {
                    alt_re
                        .captures(open_tag)
                        .and_then(|c| c.get(1).or_else(|| c.get(2)))
                        .map(|v| decode_html_entities(v.as_str().trim()))
                })
                .or_else(|| {
                    let inner = &html[open_end..end - 7];
                    let converted = mathml_to_latex(inner).trim().to_string();
                    if converted.is_empty() { None } else { Some(converted) }
                });
            if let Some(tex) = tex.filter(|t| !t.trim().is_empty()) {
                out.push_str(&html[cursor..start]);
                stats.extracted_katex_nodes += 1;
                let rendered = if is_display {
                    format!("\n$$\n{tex}\n$$\n")
                } else {
                    format!("${tex}$")
                };
                let idx = saved_math.len();
                saved_math.push(rendered);
                out.push_str(&format!("__LMDOC_MATH_BLOCK_{idx}__"));
                cursor = end;
                continue;
            }
        }
        out.push_str(&html[cursor..open_end]);
        cursor = open_end;
    }
    out.push_str(&html[cursor..]);
    out
}

fn extract_mathml_fallback_from_block(block: &str) -> Option<String> {
    let lower = block.to_ascii_lowercase();
    static OPEN_MATH_RE: OnceLock<Regex> = OnceLock::new();
    let open_re = OPEN_MATH_RE.get_or_init(|| Regex::new(r"(?i)<math\b[^>]*>").unwrap());
    let m = open_re.find(block)?;
    let end = find_balanced_tag_end(&lower, "math", m.end())?;
    let inner = &block[m.end()..end - 7];
    let tex = mathml_to_latex(inner).trim().to_string();
    if tex.is_empty() { None } else { Some(tex) }
}

/// Compact MathML-to-LaTeX converter for pasteboards that strip `<annotation encoding="application/x-tex">`.
fn mathml_to_latex(mml: &str) -> String {
    let nodes = parse_mathml_children(mml);
    nodes.into_iter().map(|n| render_mathml_node(&n)).collect::<Vec<_>>().join("")
}

#[derive(Debug)]
enum MmlNode {
    Text(String),
    Elem(String, Vec<MmlNode>),
}

fn parse_mathml_children(src: &str) -> Vec<MmlNode> {
    static TAG_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    let open_re = TAG_OPEN_RE.get_or_init(|| Regex::new(r"(?i)<([a-z][a-z0-9:-]*)\b[^>]*>").unwrap());
    let lower = src.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut cursor = 0usize;

    while cursor < src.len() {
        let Some(caps) = open_re.captures(&src[cursor..]) else {
            let txt = decode_html_entities(&src[cursor..]);
            if !txt.trim().is_empty() {
                out.push(MmlNode::Text(txt));
            }
            break;
        };
        let full = caps.get(0).unwrap();
        let start = cursor + full.start();
        let open_end = cursor + full.end();
        if start > cursor {
            let txt = decode_html_entities(&src[cursor..start]);
            if !txt.trim().is_empty() {
                out.push(MmlNode::Text(txt));
            }
        }
        let raw_tag = caps[1].to_ascii_lowercase();
        let tag = raw_tag.rsplit(':').next().unwrap_or(&raw_tag).to_string();
        if full.as_str().trim_end().ends_with("/>") {
            cursor = open_end;
            continue;
        }
        if let Some(end) = find_balanced_tag_end(&lower, &raw_tag, open_end) {
            let close_len = raw_tag.len() + 3;
            let inner = &src[open_end..end.saturating_sub(close_len)];
            if !matches!(tag.as_str(), "annotation" | "annotation-xml") {
                out.push(MmlNode::Elem(tag, parse_mathml_children(inner)));
            }
            cursor = end;
        } else {
            cursor = open_end;
        }
    }
    out
}

fn render_mathml_node(node: &MmlNode) -> String {
    match node {
        MmlNode::Text(t) => map_mathml_symbols(t.trim()),
        MmlNode::Elem(tag, children) => {
            let render_child = |idx: usize| -> String {
                children.get(idx).map(render_mathml_node).unwrap_or_default()
            };
            match tag.as_str() {
                "mi" | "mn" | "mo" => children.iter().map(render_mathml_node).collect(),
                "mtext" => {
                    let raw: String = children
                        .iter()
                        .map(|c| match c {
                            MmlNode::Text(t) => t.clone(),
                            _ => render_mathml_node(c),
                        })
                        .collect();
                    let t = raw.trim();
                    if t.is_empty() { String::new() } else { format!(r"\text{{{t}}}") }
                }
                "mfrac" => format!(r"\frac{{{}}}{{{}}}", render_child(0), render_child(1)),
                "msqrt" => {
                    let body: String = children.iter().map(render_mathml_node).collect();
                    format!(r"\sqrt{{{body}}}")
                }
                "mroot" => format!(r"\sqrt[{}]{{{}}}", render_child(1), render_child(0)),
                "msup" => format!("{{{}}}^{{{}}}", render_child(0), render_child(1)),
                "msub" => format!("{{{}}}_{{{}}}", render_child(0), render_child(1)),
                "msubsup" => format!("{{{}}}_{{{}}}^{{{}}}", render_child(0), render_child(1), render_child(2)),
                "mover" => {
                    let base = render_child(0);
                    let accent = render_child(1);
                    match accent.as_str() {
                        "^" | "\u{02C6}" => format!(r"\hat{{{base}}}"),
                        "~" | "\u{02DC}" => format!(r"\tilde{{{base}}}"),
                        "\u{20D7}" | r"\to" | "→" => format!(r"\vec{{{base}}}"),
                        "¯" | "−" | "-" => format!(r"\bar{{{base}}}"),
                        _ => format!(r"\overset{{{accent}}}{{{base}}}"),
                    }
                }
                "munder" => format!("{{{}}}_{{{}}}", render_child(0), render_child(1)),
                "munderover" => format!("{{{}}}_{{{}}}^{{{}}}", render_child(0), render_child(1), render_child(2)),
                "mtable" => {
                    let rows: Vec<String> = children
                        .iter()
                        .filter_map(|c| match c {
                            MmlNode::Elem(t, tds) if t == "mtr" => {
                                let cols: Vec<String> = tds.iter().map(render_mathml_node).collect();
                                Some(cols.join(" & "))
                            }
                            _ => None,
                        })
                        .collect();
                    format!(r"\begin{{matrix}} {} \end{{matrix}}", rows.join(r" \\ "))
                }
                "mspace" => " ".to_string(),
                _ => children.iter().map(render_mathml_node).collect(),
            }
        }
    }
}

fn map_mathml_symbols(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '∑' => out.push_str(r"\sum "),
            '∏' => out.push_str(r"\prod "),
            '∫' => out.push_str(r"\int "),
            '∂' => out.push_str(r"\partial "),
            '∇' => out.push_str(r"\nabla "),
            '∞' => out.push_str(r"\infty "),
            '≤' => out.push_str(r" \le "),
            '≥' => out.push_str(r" \ge "),
            '≠' => out.push_str(r" \ne "),
            '≈' => out.push_str(r" \approx "),
            '×' => out.push_str(r" \times "),
            '·' | '⋅' => out.push_str(r" \cdot "),
            '±' => out.push_str(r" \pm "),
            '→' => out.push_str(r" \to "),
            '⇒' => out.push_str(r" \Rightarrow "),
            '⇔' => out.push_str(r" \Leftrightarrow "),
            '∈' => out.push_str(r" \in "),
            '∉' => out.push_str(r" \notin "),
            '⊂' => out.push_str(r" \subset "),
            '⊆' => out.push_str(r" \subseteq "),
            '∪' => out.push_str(r" \cup "),
            '∩' => out.push_str(r" \cap "),
            '∀' => out.push_str(r"\forall "),
            '∃' => out.push_str(r"\exists "),
            '−' => out.push('-'),
            'α' => out.push_str(r"\alpha "),
            'β' => out.push_str(r"\beta "),
            'γ' => out.push_str(r"\gamma "),
            'δ' => out.push_str(r"\delta "),
            'ε' | 'ϵ' => out.push_str(r"\epsilon "),
            'ζ' => out.push_str(r"\zeta "),
            'η' => out.push_str(r"\eta "),
            'θ' => out.push_str(r"\theta "),
            'λ' => out.push_str(r"\lambda "),
            'μ' => out.push_str(r"\mu "),
            'ν' => out.push_str(r"\nu "),
            'ξ' => out.push_str(r"\xi "),
            'π' => out.push_str(r"\pi "),
            'ρ' => out.push_str(r"\rho "),
            'σ' => out.push_str(r"\sigma "),
            'τ' => out.push_str(r"\tau "),
            'φ' | 'ϕ' => out.push_str(r"\phi "),
            'χ' => out.push_str(r"\chi "),
            'ψ' => out.push_str(r"\psi "),
            'ω' => out.push_str(r"\omega "),
            'Γ' => out.push_str(r"\Gamma "),
            'Δ' => out.push_str(r"\Delta "),
            'Θ' => out.push_str(r"\Theta "),
            'Λ' => out.push_str(r"\Lambda "),
            'Ξ' => out.push_str(r"\Xi "),
            'Π' => out.push_str(r"\Pi "),
            'Σ' => out.push_str(r"\Sigma "),
            'Φ' => out.push_str(r"\Phi "),
            'Ψ' => out.push_str(r"\Psi "),
            'Ω' => out.push_str(r"\Omega "),
            _ => out.push(ch),
        }
    }
    out
}

/// Case-insensitive balanced HTML tag end finder operating on an already-lowercased HTML slice.
fn find_balanced_tag_end(lower: &str, tag: &str, start_after_open: usize) -> Option<usize> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut depth = 1usize;
    let mut pos = start_after_open;

    while pos < lower.len() {
        let rest = &lower[pos..];
        let next_open = find_tag_open(rest, &open_prefix);
        let next_close = rest.find(&close_tag);

        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                depth += 1;
                pos += o + open_prefix.len();
            }
            (_, Some(c)) => {
                depth -= 1;
                pos += c + close_tag.len();
                if depth == 0 {
                    return Some(pos);
                }
            }
            _ => return None,
        }
    }
    None
}

/// Hoists leading/trailing spaces outside inline Markdown delimiters (`**`, `*`, `~~`, `==`)
/// and drops empty formatted tags so `<strong> </strong>` never emits `****` and `<em> x </em>` parses cleanly.
fn wrap_inline_delim(raw: &str, delim: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return raw.to_string();
    }
    let lead_len = raw.len() - raw.trim_start().len();
    let trail_len = raw.len() - raw.trim_end().len();
    let lead = &raw[..lead_len];
    let trail = &raw[raw.len() - trail_len..];
    format!("{lead}{delim}{trimmed}{delim}{trail}")
}

fn find_tag_open(haystack: &str, open_prefix: &str) -> Option<usize> {
    let mut search_from = 0;
    while let Some(rel) = haystack[search_from..].find(open_prefix) {
        let idx = search_from + rel;
        let after_idx = idx + open_prefix.len();
        let next_byte = haystack.as_bytes().get(after_idx).copied();
        if matches!(next_byte, Some(b' ' | b'>' | b'\t' | b'\n' | b'\r' | b'/')) {
            // Skip self-closing `<tag .../>` so it does not falsely increment nesting depth
            if let Some(gt_rel) = haystack[after_idx..].find('>') {
                let tag_body = haystack[after_idx..after_idx + gt_rel].trim_end();
                if tag_body.ends_with('/') {
                    search_from = after_idx + gt_rel + 1;
                    continue;
                }
            }
            return Some(idx);
        }
        search_from = after_idx;
    }
    None
}

pub(crate) fn decode_html_entities(s: &str) -> String {
    let mut out = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&times;", "×")
        .replace("&plusmn;", "±")
        .replace("&le;", "≤")
        .replace("&ge;", "≥")
        .replace("&ne;", "≠")
        .replace("&approx;", "≈")
        .replace("&deg;", "°")
        .replace("&mu;", "μ")
        .replace("&alpha;", "α")
        .replace("&beta;", "β")
        .replace("&gamma;", "γ")
        .replace("&delta;", "δ")
        .replace("&pi;", "π")
        .replace("&sigma;", "σ")
        .replace("&omega;", "ω");

    static NUM_ENT_RE: OnceLock<Regex> = OnceLock::new();
    let re = NUM_ENT_RE.get_or_init(|| Regex::new(r"&#(?:x([0-9a-fA-F]+)|(\d+));").unwrap());
    out = re
        .replace_all(&out, |caps: &regex::Captures| {
            let code = if let Some(hex) = caps.get(1) {
                u32::from_str_radix(hex.as_str(), 16).ok()
            } else if let Some(dec) = caps.get(2) {
                dec.as_str().parse::<u32>().ok()
            } else {
                None
            };
            code.and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_katex_without_duplication() {
        let html = r#"<p>能量公式：<span class="katex"><span class="katex-mathml"><math><semantics><mrow>E=mc^2</mrow><annotation encoding="application/x-tex">E = mc^2</annotation></semantics></math></span><span class="katex-html">E=mc2</span></span>。</p>"#;
        let input = ClipboardInput::from_clipboard("能量公式：E=mc^2E=mc2。", Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert_eq!(stats.extracted_katex_nodes, 1);
        assert!(out.contains("$E = mc^2$"));
        assert!(!out.contains("E=mc2"));
    }

    #[test]
    fn copy_button_prefers_lossless_markdown_plain_over_html_wrapper() {
        let md = "## 实验结果\n\n公式：\\(E = mc^2\\)\n\n```rust\nfn main() {}\n```";
        let html = "<h2>实验结果</h2><p>公式：<span class=\"katex\">E=mc2</span></p>";
        let input = ClipboardInput::from_clipboard(md, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(!stats.used_html_track);
        assert_eq!(out, md);
    }

    #[test]
    fn drag_select_recovers_headings_code_links_ol_and_gemini_math_without_ui_chrome() {
        let html = r#"
            <h2>核心步骤</h2>
            <p>参考 <a href="https://example.org">论文</a>，能量满足 <span data-math="E = h\nu"><span class="inner">E=hv</span></span>。</p>
            <div data-math="\int_0^1 x^2 dx"><div class="katex-display">integral</div></div>
            <ol><li>第一步</li><li>第二步</li></ol>
            <div class="code-box"><button>Copy code</button><pre><code class="language-python"># init
print("hi")</code></pre></div>
        "#;
        let plain = "核心步骤\n参考 论文，能量满足 E=hv。\nintegral\n第一步\n第二步\nCopy code\n# init\nprint(\"hi\")";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert_eq!(stats.extracted_katex_nodes, 2);
        assert!(out.contains("## 核心步骤"));
        assert!(out.contains("[论文](https://example.org)"));
        assert!(out.contains(r"$E = h\nu$"));
        assert!(out.contains(r"\int_0^1 x^2 dx"));
        assert!(!out.contains("integral"));
        assert!(out.contains("1. 第一步"));
        assert!(out.contains("2. 第二步"));
        assert!(out.contains("```python\n# init\nprint(\"hi\")\n```"));
        assert!(!out.contains("Copy code"));
    }

    #[test]
    fn drag_selected_python_comment_does_not_falsely_trigger_markdown_track() {
        let html = r#"<h3>示例</h3><pre><code class="language-python"># compute sum
x = 1 + 2</code></pre>"#;
        let plain = "示例\n# compute sum\nx = 1 + 2";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert!(out.contains("### 示例"));
        assert!(out.contains("```python\n# compute sum\nx = 1 + 2\n```"));
    }

    #[test]
    fn extracts_doubao_data_latex_mathjax_v3_and_mark_highlight() {
        let html = r#"<p>重点：<mark>核心结论</mark>，豆包公式 <span data-latex="\alpha + \beta">a+b</span>，MathJax <mjx-container display="true"><mjx-assistive-mml><math><semantics><annotation encoding="application/x-tex">\sum_{i=1}^n i</annotation></semantics></math></mjx-assistive-mml></mjx-container>。</p>"#;
        let plain = "重点：核心结论，豆包公式 a+b，MathJax sum。";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert_eq!(stats.extracted_katex_nodes, 2);
        assert!(out.contains("==核心结论=="));
        assert!(out.contains(r"$\alpha + \beta$"));
        assert!(out.contains(r"\sum_{i=1}^n i"));
    }

    #[test]
    fn katex_prose_does_not_false_trigger_html_track_and_currency_does_not_suppress_math() {
        // 1. Plain Markdown mentioning "katex" in prose must stay on Markdown track
        let html_prose = "<p>我们在前端使用 katex 渲染公式。</p>";
        let plain_md = "## 说明\n\n我们在前端使用 **katex** 渲染公式。";
        let input1 = ClipboardInput::from_clipboard(plain_md, Some(html_prose.to_string()));
        let mut stats1 = CleanStats::default();
        let out1 = extract_clipboard(&input1, &mut stats1);
        assert!(!stats1.used_html_track);
        assert!(out1.contains("## 说明"));

        // 2. Drag-selected HTML with rendered KaTeX + currency "$100" in plain text MUST use HTML track
        let html_math = r#"<p>预算为 $100，满足 <span class="katex"><span class="katex-mathml"><math><semantics><annotation encoding="application/x-tex">x \le 100</annotation></semantics></math></span></span>。</p>"#;
        let plain_drag = "预算为 $100，满足 x <= 100。";
        let input2 = ClipboardInput::from_clipboard(plain_drag, Some(html_math.to_string()));
        let mut stats2 = CleanStats::default();
        let out2 = extract_clipboard(&input2, &mut stats2);
        assert!(stats2.used_html_track);
        assert!(out2.contains(r"$x \le 100$"));
    }

    #[test]
    fn katex_inequalities_single_quotes_and_div_display_stay_intact() {
        let html = r#"<p>条件：<span class='katex'><annotation encoding='application/x-tex'>a < b \text{ and } c > d</annotation><span>a<b</span></span></p><div class="katex-display"><span class="katex"><annotation encoding="application/x-tex">\sum_{i<n} x_i</annotation></span></div><span data-math='x < y'>x<y</span>"#;
        let plain = "条件：a < b and c > d";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert_eq!(stats.extracted_katex_nodes, 3);
        assert!(out.contains(r"$a < b \text{ and } c > d$"));
        assert!(out.contains(r"\sum_{i<n} x_i"));
        assert!(out.contains("$x < y$"));
    }

    #[test]
    fn bold_inside_inline_code_hoists_outside_backticks() {
        let html = r"<p>使用 <code><strong>SELL-32</strong></code> 与 <strong><code>uint4</code></strong> 布局。</p>";
        let plain = "使用 SELL-32 与 uint4 布局。";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert!(out.contains("**`SELL-32`**"), "got: {out}");
        assert!(out.contains("**`uint4`**"), "got: {out}");
        assert!(!out.contains("`**SELL-32**`"), "must not leak ** inside code: {out}");
    }

    #[test]
    fn strips_general_web_chrome_blocks_and_recovers_lazy_loaded_images() {
        let html = r#"<header><nav>首页 / 专栏</nav></header><article><h2>实验总结</h2><p>正文内容。</p><img src="data:image/svg+xml;base64,PHN2Zz4=" data-src="https://example.com/fig1.png" alt="图1" /><aside>相关推荐广告</aside></article><footer>版权所有</footer>"#;
        let plain = "首页 / 专栏\n实验总结\n正文内容。\n相关推荐广告\n版权所有";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert!(out.contains("## 实验总结"));
        assert!(out.contains("![图1](https://example.com/fig1.png)"), "got: {out}");
        assert!(!out.contains("相关推荐广告"), "aside should be stripped: {out}");
        assert!(!out.contains("版权所有"), "footer should be stripped: {out}");
        assert!(!out.contains("首页 / 专栏"), "header/nav should be stripped: {out}");
    }

    #[test]
    fn gemini_app_custom_math_tags_mathml_fallback_and_table_math_restore_cleanly() {
        let html = r#"
            <h2>实验结论
            与推导</h2>
            <p><span style="font-weight: 700">重要提示</span>：行内 <math-inline data-math="E = mc^2">E=mc2</math-inline> 与独立 MathML <math><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>+</mo><msqrt><mi>x</mi></msqrt></math>。</p>
            <math-block data-math="\int_0^1 x^2 dx">integral</math-block>
            <table><tr><th>项</th><th>公式</th></tr><tr><td>能量</td><td><span class="katex"><annotation encoding="application/x-tex">\alpha + \beta</annotation></span></td></tr></table>
            <blockquote><p>第一段引用</p><p>第二段引用</p></blockquote>
        "#;
        let plain = "实验结论\n与推导\n重要提示：行内 E=mc2 与独立 MathML a/b+x。\nintegral\n项 公式\n能量 a+b\n第一段引用\n第二段引用";
        let input = ClipboardInput::from_clipboard(plain, Some(html.to_string()));
        let mut stats = CleanStats::default();
        let out = extract_clipboard(&input, &mut stats);
        assert!(stats.used_html_track);
        assert!(out.contains("## 实验结论 与推导"), "got: {out}");
        assert!(out.contains("**重要提示**"), "got: {out}");
        assert!(out.contains("$E = mc^2$"), "got: {out}");
        assert!(out.contains(r"$\frac{a}{b}+\sqrt{x}$"), "got: {out}");
        assert!(out.contains(r"\int_0^1 x^2 dx"), "got: {out}");
        assert!(out.contains(r"$\alpha + \beta$"), "table math must be restored: {out}");
        assert!(!out.contains("__LMDOC_MATH_BLOCK_"), "must not leak math placeholder: {out}");
        assert!(out.contains("> 第一段引用\n> 第二段引用"), "got: {out}");
    }
}
