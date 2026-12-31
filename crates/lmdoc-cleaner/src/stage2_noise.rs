use crate::{CleanOptions, CleanStats};
use regex::Regex;
use std::sync::OnceLock;

/// Stage 2: Character and noise purification with strict inviolable-zone protection.
///
/// Key first-principles invariants:
/// - **Never mutate inside fenced code blocks** (```` ``` ```` / `~~~`) or **inline code spans** (`` `...` ``).
/// - **Preserve ZWJ (`\u{200D}`)** so compound emojis (`👨‍💻`, `👩‍🔬`) never shatter.
/// - **Context-gated UI chrome removal**: bare words like `"Copy"` / `"复制"` / `"Edit"` are
///   only removed when immediately preceding a code fence, preventing false deletion of real prose.
/// - **Safe pleasantry trimming**: never deletes headings/lists/tables/quotes and never empties
///   a single-line document.
pub fn purify_noise(input: &str, opts: &CleanOptions, stats: &mut CleanStats) -> String {
    // 1. Strip genuinely invisible noise (ZWSP, ZWNJ, BOM, soft hyphen, bidi LRM/RLM, word joiner)
    //    & normalize line endings and exotic Unicode spaces (NBSP, narrow NBSP, en/em/thin spaces,
    //    LS/PS). Intentionally preserve `\u{200D}` (ZWJ) and `\u{3000}` (CJK ideographic space).
    let s = input
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}'], "\n")
        .replace('\u{2029}', "\n\n")
        .replace(
            [
                '\u{200B}', '\u{200C}', '\u{200E}', '\u{200F}', '\u{2060}', '\u{FEFF}', '\u{00AD}',
                '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}',
                '\u{2068}', '\u{2069}',
            ],
            "",
        )
        .replace(
            [
                '\u{00A0}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}',
                '\u{2008}', '\u{2009}', '\u{200A}', '\u{202F}', '\u{205F}',
            ],
            " ",
        );

    // 2. Strip `<think>...</think>` blocks ONLY outside fenced code blocks
    let s = if opts.strip_thinking_blocks {
        strip_think_blocks_outside_fences(&s)
    } else {
        s
    };

    // 3. Process line-by-line with CommonMark fence + bounded display-math tracking & inline-code/math protection
    let raw_lines: Vec<&str> = s.lines().collect();
    let mut lines: Vec<String> = Vec::with_capacity(raw_lines.len());
    let mut active_fence: Option<(u8, usize)> = None;
    let mut active_math_closer: Option<&'static str> = None;

    for (idx, raw_line) in raw_lines.iter().enumerate() {
        let line = if active_fence.is_none() && active_math_closer.is_none() {
            strip_leading_ideographic_space_before_md(raw_line)
        } else {
            *raw_line
        };
        let trimmed = line.trim();
        if let Some((fc, flen)) = active_fence {
            if is_fence_closer(trimmed, fc, flen) {
                active_fence = None;
            }
            lines.push(line.to_string());
            continue;
        } else if let Some(fence) = parse_fence_opener(trimmed) {
            active_fence = Some(fence);
            lines.push(line.to_string());
            continue;
        }

        let trimmed_no_punct = trimmed.trim_end_matches(['。', '.', ',', '，', ';', '；']);
        if let Some(closer) = active_math_closer {
            if trimmed_no_punct == closer || trimmed_no_punct.ends_with(closer) {
                active_math_closer = None;
            }
            lines.push(line.to_string());
            continue;
        }
        // Bounded look-ahead for multi-line `$$`, `\[`, `\\[` so unclosed delimiters never swallow the doc
        if let Some(closer) = detect_multiline_math_opener(trimmed, trimmed_no_punct, &raw_lines[idx + 1..]) {
            active_math_closer = Some(closer);
            lines.push(line.to_string());
            continue;
        }

        // Filter leaked web UI chrome lines (context-gated for short generic words)
        if is_leaked_ui_chrome_line(trimmed, &raw_lines[idx + 1..]) {
            stats.stripped_pleasantry_lines += 1;
            continue;
        }

        if opts.strip_thinking_blocks && is_thinking_duration_header(trimmed) {
            stats.stripped_pleasantry_lines += 1;
            continue;
        }

        // Strip LLM web citations ONLY outside inline code (`...`) and inline math ($...$)
        let mut processed = if opts.strip_web_citations {
            strip_citations_outside_protected_spans(line, stats)
        } else {
            line.to_string()
        };

        if opts.normalize_emoji_bullets {
            processed = normalize_emoji_bullet_line(&processed);
        }

        lines.push(processed);
    }

    // 4. Trim leading/trailing AI conversational pleasantries (with safety guards)
    if opts.strip_ai_pleasantries {
        trim_ai_pleasantries(&mut lines, stats);
    }

    lines.join("\n")
}

/// Strips `<think>` / `<thinking>` / `<thought>` / `<antThinking>` / `<grok:render>` blocks
/// only outside fenced code blocks so documentation/code examples are never corrupted.
fn strip_think_blocks_outside_fences(input: &str) -> String {
    if !input.contains('<') {
        return input.to_string();
    }
    static THINK_RE: OnceLock<Regex> = OnceLock::new();
    static ARTIFACT_TAG_RE: OnceLock<Regex> = OnceLock::new();
    let re = THINK_RE.get_or_init(|| {
        Regex::new(
            r"(?is)(?:<(?:think|thinking|thought|antThinking|reasoning|reflection)\b[^>]*>.*?</(?:think|thinking|thought|antThinking|reasoning|reflection)>|<grok:render\b[^>]*>.*?</grok:render>|<details\b[^>]*>\s*<summary\b[^>]*>[^<]*(?:Thinking|Thought|深度思考|思考过程)[^<]*</summary>.*?</details>)\s*",
        )
        .unwrap()
    });
    let artifact_re = ARTIFACT_TAG_RE
        .get_or_init(|| Regex::new(r"(?i)</?antArtifact\b[^>]*>\s*").unwrap());

    let mut out = String::with_capacity(input.len());
    let mut non_fence_buf = String::new();
    let mut active_fence: Option<(u8, usize)> = None;

    for segment in input.split_inclusive('\n') {
        let trimmed = segment.trim();
        if let Some((fc, flen)) = active_fence {
            if is_fence_closer(trimmed, fc, flen) {
                active_fence = None;
            }
            out.push_str(segment);
            continue;
        } else if let Some(fence) = parse_fence_opener(trimmed) {
            let cleaned = re.replace_all(&non_fence_buf, "");
            out.push_str(&artifact_re.replace_all(&cleaned, ""));
            non_fence_buf.clear();
            active_fence = Some(fence);
            out.push_str(segment);
            continue;
        }
        non_fence_buf.push_str(segment);
    }

    if !non_fence_buf.is_empty() {
        let cleaned = re.replace_all(&non_fence_buf, "");
        out.push_str(&artifact_re.replace_all(&cleaned, ""));
    }
    out
}

/// Strips LLM web-search citation markers on a single line while leaving `` `...` `` inline code
/// and `$...$` inline math spans completely untouched.
///
/// Covers ChatGPT (`oaicite`, `【1†source】`, `utm_source=chatgpt.com` pills, PUA `\u{E200}..`),
/// Gemini (`[cite: 1, 2]`, `[cite_start]`/`[cite_end]`), DeepSeek/Yuanbao (`[citation:1]`),
/// Kimi/Wenxin (`[^1^]`, `^[1]^`), Qwen/Metaso (`[[1]]`), and Perplexity 1-based `[1][2]` clusters
/// (while guarding against 0-indexed or short-identifier array indexing like `a[0][1]` / `dp[1][2]`).
fn strip_citations_outside_protected_spans(line: &str, stats: &mut CleanStats) -> String {
    if !line.contains('`') && !line.contains('$') {
        return strip_citations_in_plain_segment(line, stats);
    }

    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut seg_start = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'`' {
            out.push_str(&strip_citations_in_plain_segment(&line[seg_start..i], stats));
            let tick_len = line[i..].bytes().take_while(|&c| c == b'`').count();
            let delim = &line[i..i + tick_len];
            if let Some(rel_close) = line[i + tick_len..].find(delim) {
                let end = i + tick_len + rel_close + tick_len;
                out.push_str(&line[i..end]);
                i = end;
                seg_start = i;
                continue;
            } else {
                out.push_str(&line[i..]);
                return out;
            }
        }
        if b == b'$' {
            let prev_bs = line[..i].bytes().rev().take_while(|&c| c == b'\\').count();
            if prev_bs.is_multiple_of(2) {
                let is_double = line[i..].starts_with("$$");
                let delim = if is_double { "$$" } else { "$" };
                let search_from = i + delim.len();
                if let Some(rel_close) = find_unescaped_delim(&line[search_from..], delim) {
                    let inner = &line[search_from..search_from + rel_close];
                    let looks_currency = !is_double
                        && inner.starts_with(|c: char| c.is_ascii_digit())
                        && !inner.contains('\\')
                        && !inner.contains('=')
                        && !inner.contains('^')
                        && !inner.contains('_');
                    if !looks_currency {
                        out.push_str(&strip_citations_in_plain_segment(&line[seg_start..i], stats));
                        let end = search_from + rel_close + delim.len();
                        out.push_str(&line[i..end]);
                        i = end;
                        seg_start = i;
                        continue;
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }

    if seg_start < line.len() {
        out.push_str(&strip_citations_in_plain_segment(&line[seg_start..], stats));
    }
    out
}

/// Strips leading CJK ideographic spaces (`\u{3000}`) ONLY when followed by a Markdown block
/// marker (`#`, `- `, `* `, `+ `, `1. `, `> `, `|`, `｜`, ```` ``` ````, `~~~`, `$$`) so WPS/WeChat
/// indented structure still parses while normal `　　` prose paragraph indents remain untouched.
fn strip_leading_ideographic_space_before_md(line: &str) -> &str {
    if !line.starts_with('\u{3000}') {
        return line;
    }
    let rest = line.trim_start_matches('\u{3000}');
    let is_md_block = rest.starts_with('#')
        || rest.starts_with("- ")
        || rest.starts_with("* ")
        || rest.starts_with("+ ")
        || rest.starts_with("> ")
        || rest.starts_with('|')
        || rest.starts_with('｜')
        || rest.starts_with("```")
        || rest.starts_with("~~~")
        || rest.starts_with("$$")
        || {
            let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            digits > 0
                && digits <= 4
                && (rest[digits..].starts_with(". ")
                    || rest[digits..].starts_with(") ")
                    || rest[digits..].starts_with('、'))
        };
    if is_md_block { rest } else { line }
}

fn strip_citations_in_plain_segment(seg: &str, stats: &mut CleanStats) -> String {
    if !seg.contains('[')
        && !seg.contains('【')
        && !seg.contains('\u{E200}')
        && !seg.contains("contentReference")
        && !seg.contains("turn")
    {
        return seg.to_string();
    }
    static CITATION_RE: OnceLock<Regex> = OnceLock::new();
    let re = CITATION_RE.get_or_init(|| {
        Regex::new(
            r"(?:【\d+(?::\d+)?†[^】]*】|\[\d+(?::\d+)?†[^\]]*\]|【turn\d+(?:search|news|fetch|image|map|product)\d+】|cite(?:turn\d+(?:search|news|fetch|image|map|product)\d+)+|\[citation:\d+(?:[,，-]\d+)*\]|\[cite:\s*[\d,\s-]+\]|\[cite_(?:start|end)\]|\(\s*\[[^\]\n]{1,60}\]\(https?://[^)\s]*utm_source=(?:chatgpt\.com|openai|perplexity|kimi|deepseek)[^)\s]*\)\s*\)|\[[^\]\n]{1,60}\]\(https?://[^)\s]*utm_source=(?:chatgpt\.com|openai|perplexity|kimi|deepseek)[^)\s]*\)|\[\[\d{1,3}\]\]\(https?://[^)\s]+\)|\(\s*\[\d{1,3}\]\(https?://[^)\s]+\)\s*\)|(?:\[\d{1,3}\]\(https?://[^)\s]+\)){2,}|:?contentReference\[[^\]]+\]\{[^}]*\}|\u{E200}[^\u{E201}]*\u{E201}|\[\^\d+(?:[,，-]\d+)*\^\]|\^\[\d+(?:[,，-]\d+)*\]\^|\[\[\d+(?:[,，\s-]+\d+)*\]\]|(?:\[[1-9]\d{0,2}\]){2,})",
        )
        .unwrap()
    });

    let mut out = String::with_capacity(seg.len());
    let mut last = 0usize;
    for m in re.find_iter(seg) {
        let matched = m.as_str();
        let is_stacked_numeric = matched.starts_with('[')
            && !matched.starts_with("[[")
            && !matched.starts_with("[^")
            && !matched.starts_with("[cite")
            && !matched.contains('†');
        if is_stacked_numeric && is_preceded_by_short_code_ident(&seg[..m.start()]) {
            continue;
        }
        out.push_str(&seg[last..m.start()]);
        last = m.end();
        stats.stripped_citations += 1;
    }
    if last == 0 {
        return seg.to_string();
    }
    out.push_str(&seg[last..]);
    out
}

fn is_preceded_by_short_code_ident(prefix: &str) -> bool {
    let ident_len = prefix
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    if ident_len == 0 {
        return false;
    }
    let ident = &prefix[prefix.len() - ident_len..];
    ident.contains('_') || ident_len <= 3
}

/// CommonMark fenced code opener (`>= 3` backticks or tildes). Backtick fences cannot have backticks in info string.
pub(crate) fn parse_fence_opener(trimmed: &str) -> Option<(u8, usize)> {
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|&b| b == first).count();
    if len < 3 {
        return None;
    }
    let info = &trimmed[len..];
    if first == b'`' && info.contains('`') {
        return None;
    }
    Some((first, len))
}

/// CommonMark fenced code closer: only `>= fence_len` of `fence_char` with no trailing text.
pub(crate) fn is_fence_closer(trimmed: &str, fence_char: u8, fence_len: usize) -> bool {
    let len = trimmed.bytes().take_while(|&b| b == fence_char).count();
    len >= fence_len && trimmed[len..].trim().is_empty()
}

fn find_unescaped_delim(haystack: &str, delim: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(rel) = haystack[offset..].find(delim) {
        let abs = offset + rel;
        let bs = haystack[..abs].bytes().rev().take_while(|&b| b == b'\\').count();
        if bs.is_multiple_of(2) {
            return Some(abs);
        }
        offset = abs + 1;
    }
    None
}

fn detect_multiline_math_opener(
    trimmed: &str,
    trimmed_no_punct: &str,
    following: &[&str],
) -> Option<&'static str> {
    let closer = if trimmed == "$$"
        || (trimmed.starts_with("$$") && !trimmed_no_punct.ends_with("$$"))
    {
        "$$"
    } else if trimmed.starts_with(r"\\[") && !trimmed_no_punct.ends_with(r"\\]") {
        r"\\]"
    } else if trimmed.starts_with(r"\[") && !trimmed_no_punct.ends_with(r"\]") {
        r"\]"
    } else {
        return None;
    };
    for l in following {
        let t = l.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            return None;
        }
        let np = t.trim_end_matches(['。', '.', ',', '，', ';', '；']);
        if np == closer || np.ends_with(closer) {
            return Some(closer);
        }
    }
    None
}

fn is_leaked_ui_chrome_line(trimmed: &str, following_lines: &[&str]) -> bool {
    // High-confidence UI button phrases across ChatGPT / Claude / DeepSeek / Doubao / Qwen / Kimi
    if matches!(
        trimmed,
        "Copy code"
            | "复制代码"
            | "编辑代码"
            | "运行代码"
            | "已复制"
            | "Copied!"
            | "重新生成"
            | "继续生成"
            | "停止生成"
            | "Regenerate"
            | "Regenerate response"
            | "Continue generating"
            | "Stop generating"
    ) {
        return true;
    }
    // Standalone LLM platform disclaimer footers leaked during full-page or mobile app copy
    if trimmed.chars().count() <= 90 && !is_structured_markdown_line(trimmed) {
        const DISCLAIMERS: &[&str] = &[
            "内容由 AI 生成，请仔细甄别",
            "内容由AI生成，请仔细甄别",
            "以上内容由 AI 生成，仅供参考",
            "以上内容由AI生成，仅供参考",
            "本回答由 AI 生成，内容仅供参考",
            "本回答由AI生成，内容仅供参考",
            "AI 可能会犯错，请核查重要信息",
            "AI可能会犯错，请核查重要信息",
            "ChatGPT can make mistakes. Check important info.",
            "Claude can make mistakes. Please double-check responses.",
            "Gemini may display inaccurate info",
        ];
        if DISCLAIMERS.iter().any(|d| trimmed.contains(d)) {
            return true;
        }
    }
    // Merged code-block header chrome when browser selection flattens `<span>python</span><button>Copy code</button>`
    if trimmed.len() <= 40 && (trimmed.contains("Copy") || trimmed.contains("copy") || trimmed.contains("代码")) {
        static MERGED_CODE_CHROME_RE: OnceLock<Regex> = OnceLock::new();
        let merged_re = MERGED_CODE_CHROME_RE.get_or_init(|| {
            Regex::new(r"^(?i)[a-z0-9_+#.-]{1,16}\s*(?:Copy code|复制代码|编辑代码|运行代码)$")
                .unwrap()
        });
        if merged_re.is_match(trimmed) {
            return true;
        }
    }
    // Ambiguous single-word UI chrome or leaked bare language label (e.g. `python` left behind
    // after `<button>Copy code</button>` is stripped): ONLY strip if immediately followed by a code fence.
    let is_ambiguous_chrome = matches!(trimmed, "Copy" | "复制" | "Edit" | "下载" | "运行" | "展开");
    let is_bare_lang_label = matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "python"
            | "py"
            | "rust"
            | "rs"
            | "bash"
            | "sh"
            | "shell"
            | "zsh"
            | "javascript"
            | "js"
            | "typescript"
            | "ts"
            | "tsx"
            | "jsx"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "sql"
            | "html"
            | "css"
            | "c"
            | "cpp"
            | "c++"
            | "cuda"
            | "java"
            | "go"
            | "swift"
            | "kotlin"
            | "ruby"
            | "php"
            | "xml"
            | "markdown"
            | "md"
            | "latex"
            | "tex"
            | "mermaid"
            | "plaintext"
            | "text"
            | "cmake"
            | "dockerfile"
            | "diff"
            | "ini"
            | "powershell"
    );
    if is_ambiguous_chrome || is_bare_lang_label {
        let next_non_empty = following_lines
            .iter()
            .map(|l| l.trim())
            .find(|l| !l.is_empty());
        if let Some(next) = next_non_empty {
            return next.starts_with("```") || next.starts_with("~~~");
        }
    }
    false
}

fn is_thinking_duration_header(trimmed: &str) -> bool {
    if trimmed.is_empty() || trimmed.len() > 160 {
        return false;
    }
    let first = trimmed.chars().next().unwrap();
    if !matches!(first, '已' | '深' | '思' | '搜' | '显' | '隐' | 'T' | 'S' | 'R' | 'H') {
        return false;
    }
    static THINK_HEADER_RE: OnceLock<Regex> = OnceLock::new();
    let re = THINK_HEADER_RE.get_or_init(|| {
        Regex::new(
            r"^(?:(?:已深度思考|已完成深度思考|深度思考完成|已思考|深度思考|思考完成|思考过程|思考用时)(?:\s*[（(]?\s*(?:用时\s*)?(?:\d+\s*分\s*)?\d+(?:\.\d+)?\s*秒\s*[）)]?)?|已(?:阅读|搜索|查阅|参考)\s*\d+\s*(?:篇网页|个网页|篇资料|篇来源|个来源|条结果)|搜索了\s*\d+\s*(?:个网页|篇网页|条结果)|Thought for (?:\d+m\s*\d+(?:\.\d+)?s|\d+(?:\.\d+)?s|\d+(?:\.\d+)? seconds?|a few seconds?)|(?:Searched|Read|Reviewed)\s+\d+\s+(?:sites?|web\s*pages?|sources?)|Thinking(?:\.{3}|…)|Thought process|Show thinking|Hide thinking|显示思路|隐藏思路)$",
        )
        .unwrap()
    });
    re.is_match(trimmed)
}

fn normalize_emoji_bullet_line(line: &str) -> String {
    let trimmed_start = line.trim_start();
    let indent_len = line.len() - trimmed_start.len();
    let indent = &line[..indent_len];

    // Keycap numbered emoji bullets: `1️⃣ `, `2️⃣ `, ... `10️⃣ ` -> ordered list `1. `, `2. `
    const KEYCAPS: &[(&str, &str)] = &[
        ("10️⃣", "10. "),
        ("🔟", "10. "),
        ("1️⃣", "1. "),
        ("2️⃣", "2. "),
        ("3️⃣", "3. "),
        ("4️⃣", "4. "),
        ("5️⃣", "5. "),
        ("6️⃣", "6. "),
        ("7️⃣", "7. "),
        ("8️⃣", "8. "),
        ("9️⃣", "9. "),
    ];
    for (kc, ordered) in KEYCAPS {
        if let Some(rest) = trimmed_start.strip_prefix(kc) {
            return format!("{indent}{ordered}{}", rest.trim_start());
        }
    }

    const EMOJI_PREFIXES: &[&str] = &[
        "✅ ", "☑️ ", "✔️ ", "🔹 ", "🔸 ", "📌 ", "👉 ", "✨ ", "⚡ ", "💡 ", "🔥 ", "🎯 ",
        "• ", "•\t", "· ", "·\t", "▪ ", "▪\t", "▫ ", "▫\t", "◦ ", "◦\t", "● ", "●\t",
        "○ ", "○\t", "■ ", "□ ", "▶ ", "▸ ", "► ", "➤ ", "➢ ", "➜ ",
    ];

    for prefix in EMOJI_PREFIXES {
        if let Some(rest) = trimmed_start.strip_prefix(prefix) {
            return format!("{indent}- {}", rest.trim_start());
        }
    }

    // Fullwidth-paren ordered bullets from Chinese mobile LLM apps: `1）内容` -> `1. 内容`
    if trimmed_start.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) && trimmed_start.contains('）') {
        static FULLWIDTH_OL_RE: OnceLock<Regex> = OnceLock::new();
        let fw_ol = FULLWIDTH_OL_RE.get_or_init(|| Regex::new(r"^([1-9]\d?)）\s*(\S.*)$").unwrap());
        if let Some(caps) = fw_ol.captures(trimmed_start) {
            return format!("{indent}{}. {}", &caps[1], &caps[2]);
        }
    }

    line.to_string()
}

fn trim_ai_pleasantries(lines: &mut Vec<String>, stats: &mut CleanStats) {
    let non_empty_count = |ls: &[String]| ls.iter().filter(|l| !l.trim().is_empty()).count();

    // Trim leading empty lines + AI opener (never delete the only remaining line)
    while let Some(first) = lines.first() {
        let t = first.trim();
        if t.is_empty() {
            lines.remove(0);
            continue;
        }
        if non_empty_count(lines) > 1 && !is_structured_markdown_line(t) && is_leading_pleasantry(t)
        {
            lines.remove(0);
            stats.stripped_pleasantry_lines += 1;
            continue;
        }
        break;
    }

    // Trim trailing empty lines + AI closer (never delete the only remaining line)
    let mut stripped_trailing = false;
    while let Some(last) = lines.last() {
        let t = last.trim();
        if t.is_empty() {
            lines.pop();
            continue;
        }
        if non_empty_count(lines) > 1
            && !is_structured_markdown_line(t)
            && is_trailing_pleasantry(t)
        {
            lines.pop();
            stats.stripped_pleasantry_lines += 1;
            stripped_trailing = true;
            continue;
        }
        break;
    }

    // If a trailing AI closer was stripped, also remove any dangling separator HR (`---`/`***`/`___`)
    // that only existed to separate the main answer from the follow-up offer.
    if stripped_trailing {
        while let Some(last) = lines.last() {
            let t = last.trim();
            if t.is_empty() {
                lines.pop();
                continue;
            }
            let is_hr = t.len() >= 3
                && (t.chars().all(|c| c == '-' || c == ' ') && t.matches('-').count() >= 3
                    || t.chars().all(|c| c == '*' || c == ' ') && t.matches('*').count() >= 3
                    || t.chars().all(|c| c == '_' || c == ' ') && t.matches('_').count() >= 3);
            if is_hr && non_empty_count(lines) > 1 {
                lines.pop();
                continue;
            }
            break;
        }
    }
}

fn is_structured_markdown_line(trimmed: &str) -> bool {
    trimmed.starts_with('#')
        || trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with('>')
        || trimmed.starts_with('|')
        || trimmed.starts_with("```")
}

fn is_leading_pleasantry(line: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "好的，以下是",
        "好的！以下是",
        "好的, 以下是",
        "好的，我来为您",
        "好的，我将为您",
        "当然，以下是",
        "当然！以下是",
        "没问题，以下是",
        "以下是为您整理的",
        "以下为您整理",
        "以下为你整理",
        "下面为您整理",
        "下面我将为您",
        "这里为您整理",
        "为您整理了",
        "为您总结如下",
        "Sure, here is",
        "Sure! Here is",
        "Certainly! Here is",
        "Of course! Here is",
        "Here is the",
        "Here's the",
        "Here's a ",
    ];
    PREFIXES.iter().any(|p| line.starts_with(p)) && line.chars().count() <= 85
}

fn is_trailing_pleasantry(line: &str) -> bool {
    const PATTERNS: &[&str] = &[
        "希望这对您有帮助",
        "希望对你有帮助",
        "希望以上内容对你有所帮助",
        "如果您还有其他问题",
        "如果你还有其他问题",
        "如果还有其他需要",
        "如果您需要进一步",
        "如果你需要进一步",
        "如果需要我继续",
        "我可以为您进一步",
        "如有需要，",
        "欢迎随时提问",
        "有任何问题欢迎",
        "如需进一步调整",
        "Let me know if you need",
        "Hope this helps",
        "Feel free to ask",
        "If you'd like,",
        "Would you like me to",
    ];
    PATTERNS.iter().any(|p| line.contains(p)) && line.chars().count() <= 85
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_chatgpt_oaicite_thinking_headers_ui_chrome_and_normalizes_keycaps() {
        let raw = "已深度思考（用时 14 秒）\n\
1️⃣ 第一条结论:contentReference[oaicite:0]{index=0}\n\
2️⃣ 第二条结论\n\
Copy code\n\
```python\n\
print('ok')\n\
```";
        let mut stats = CleanStats::default();
        let out = purify_noise(raw, &CleanOptions::default(), &mut stats);
        assert!(!out.contains("已深度思考"));
        assert!(!out.contains("oaicite"));
        assert!(!out.contains("Copy code"));
        assert!(out.contains("1. 第一条结论"));
        assert!(out.contains("2. 第二条结论"));
        assert!(stats.stripped_citations >= 1);
    }

    #[test]
    fn never_corrupts_code_blocks_inline_code_zwj_emojis_or_real_words() {
        let raw = "工程师 👨‍💻 使用 `[cite: 1]` 作为占位符。\n\n\
Copy\n\n\
```xml\n\
<think>keep this example intact [citation:1]</think>\n\
```\n\n\
- 欢迎随时提问（这是真实列表项，不能被误删）";
        let mut stats = CleanStats::default();
        let out = purify_noise(raw, &CleanOptions::default(), &mut stats);
        // ZWJ emoji preserved intact
        assert!(out.contains("👨‍💻"));
        // Inline code `[cite: 1]` preserved
        assert!(out.contains("`[cite: 1]`"));
        // `<think>` and `[citation:1]` inside code fence preserved
        assert!(out.contains("<think>keep this example intact [citation:1]</think>"));
        // Bare "Copy" immediately before code fence IS stripped
        assert!(!out.lines().any(|l| l.trim() == "Copy"));
        // Structured list item containing "欢迎随时提问" is NOT stripped
        assert!(out.contains("- 欢迎随时提问"));
    }

    #[test]
    fn preserves_bare_copy_or_edit_when_not_adjacent_to_code_fence() {
        let raw = "## 菜单项\n\nCopy\n\nEdit\n\nPaste";
        let mut stats = CleanStats::default();
        let out = purify_noise(raw, &CleanOptions::default(), &mut stats);
        assert!(out.contains("Copy"));
        assert!(out.contains("Edit"));
    }

    #[test]
    fn covers_all_domestic_and_international_llm_citations_and_thinking_headers() {
        let chatgpt_pill = concat!(
            "([docs](",
            "https",
            "://docs.local/a?utm_source=chatgpt.com))"
        );
        let raw = format!(
            "思考完成（用时 1 分 12 秒）\n\
显示思路\n\
<antThinking>internal chain</antThinking>\n\
<grok:render type=\"card\">card</grok:render>\n\
<antArtifact identifier=\"doc-1\">## 综合结论</antArtifact>\n\n\
ChatGPT 来源 {chatgpt_pill}，\
Gemini 来源[cite: 1, 2][cite_start]，\
Kimi 来源[^1^]，文心来源^[2]^，千问秘塔来源[[3, 4]]，\
Perplexity 来源[1][2]，WikiLink [[正常词条]] 必须保留。\n\
运行代码\n\
```python\n\
print('[[1]]')\n\
```"
        );
        let mut stats = CleanStats::default();
        let out = purify_noise(&raw, &CleanOptions::default(), &mut stats);
        assert!(!out.contains("思考完成"));
        assert!(!out.contains("显示思路"));
        assert!(!out.contains("internal chain"));
        assert!(!out.contains("grok:render"));
        assert!(!out.contains("antArtifact"));
        assert!(out.contains("## 综合结论"));
        assert!(!out.contains("utm_source=chatgpt.com"));
        assert!(!out.contains("[cite:"));
        assert!(!out.contains("[cite_start]"));
        assert!(!out.contains("[^1^]"));
        assert!(!out.contains("^[2]^"));
        assert!(!out.contains("[[3, 4]]"));
        assert!(!out.contains("[1][2]"));
        // Non-numeric WikiLink and code-block contents MUST survive
        assert!(out.contains("[[正常词条]]"));
        assert!(out.contains("print('[[1]]')"));
        assert!(!out.lines().any(|l| l.trim() == "运行代码"));
    }

    #[test]
    fn guards_math_brackets_and_short_code_array_indexing_against_false_stripping() {
        let raw = "动态规划转移方程 dp[1][2] = a[0][1] + mat_x[2][3]，\
行内公式 $A[[1]] + B[1][2]$ 与块公式：\n\
$$\n\
M[1][2] = [[1]]\n\
$$\n\
而句末真实引用仍会被剥离[1][2]。";
        let mut stats = CleanStats::default();
        let out = purify_noise(raw, &CleanOptions::default(), &mut stats);
        assert!(out.contains("dp[1][2]"));
        assert!(out.contains("a[0][1]"));
        assert!(out.contains("mat_x[2][3]"));
        assert!(out.contains("$A[[1]] + B[1][2]$"));
        assert!(out.contains("M[1][2] = [[1]]"));
        assert!(!out.contains("剥离[1][2]"));
        assert!(out.contains("剥离。"));
    }

    #[test]
    fn strips_numeric_citation_links_ui_footers_bare_thinking_and_unicode_bullets() {
        let raw = "已深度思考\n\
Thinking...\n\
● 第一项结论[[1]](https://example.com/a)与([2](https://example.com/b))。\n\
➤ 第二项结论。\n\
重新生成\n\
Regenerate response";
        let mut stats = CleanStats::default();
        let out = purify_noise(raw, &CleanOptions::default(), &mut stats);
        assert!(!out.contains("已深度思考"));
        assert!(!out.contains("Thinking..."));
        assert!(!out.contains("https://example.com"));
        assert!(!out.contains("重新生成"));
        assert!(!out.contains("Regenerate response"));
        assert!(out.contains("- 第一项结论与。"));
        assert!(out.contains("- 第二项结论。"));
    }

    #[test]
    fn normalizes_mobile_app_tab_bullets_and_fullwidth_ordered_markers() {
        let raw = "•\t第一点说明\n· 第二点说明\n1）步骤一\n2）步骤二";
        let mut stats = CleanStats::default();
        let out = purify_noise(raw, &CleanOptions::default(), &mut stats);
        assert!(out.contains("- 第一点说明"), "got: {out}");
        assert!(out.contains("- 第二点说明"), "got: {out}");
        assert!(out.contains("1. 步骤一"), "got: {out}");
        assert!(out.contains("2. 步骤二"), "got: {out}");
    }
}
