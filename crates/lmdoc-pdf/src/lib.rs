//! Multi-track PDF exporter for LMDoc.
//!
//! - **Standalone Direct HTML-to-PDF Track (Zero Office Dependency, Fast)**:
//!   - macOS: Bundled native WebKit helper (`lmdoc-html2pdf`) -> Headless Chrome/Edge/Brave.
//!   - Windows: Pre-installed Microsoft Edge (`msedge.exe`) -> Chrome/Brave (`--headless=new` / `--headless` with isolated `--user-data-dir` and temp PDF staging).
//! - **Office DOCX-to-PDF Track (Pixel-identical to DOCX)**:
//!   - Converts `.docx` silently via locally installed LibreOffice Headless (`soffice --headless --convert-to pdf`)
//!     or Microsoft Word (macOS AppleScript / Windows COM automation).

use lmdoc_ast::Document;
use lmdoc_theme::ThemeSpec;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("未检测到可用的 PDF 导出引擎（macOS 需要内置 lmdoc-html2pdf 或 Chrome/Edge；Windows 需要 Edge/Chrome；或安装 LibreOffice/Word）")]
    NoEngineAvailable,
    #[error("PDF 转换引擎 '{backend}' 执行失败: {message}")]
    ConversionFailed { backend: String, message: String },
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSpecMm {
    pub width_mm: f64,
    pub height_mm: f64,
    pub margin_top_mm: f64,
    pub margin_bottom_mm: f64,
    pub margin_left_mm: f64,
    pub margin_right_mm: f64,
}

impl Default for PageSpecMm {
    fn default() -> Self {
        Self {
            width_mm: 210.0,
            height_mm: 297.0,
            margin_top_mm: 25.4,
            margin_bottom_mm: 25.4,
            margin_left_mm: 25.4,
            margin_right_mm: 25.4,
        }
    }
}

impl PageSpecMm {
    pub fn from_theme(theme: &ThemeSpec) -> Self {
        Self {
            width_mm: theme.paper.width_mm,
            height_mm: theme.paper.height_mm,
            margin_top_mm: theme.paper.margin_top_mm,
            margin_bottom_mm: theme.paper.margin_bottom_mm,
            margin_left_mm: theme.paper.margin_left_mm,
            margin_right_mm: theme.paper.margin_right_mm,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfBackend {
    /// Bundled native macOS WebKit HTML-to-PDF helper (`lmdoc-html2pdf`).
    MacWebKit(PathBuf),
    /// Headless Chromium / Microsoft Edge / Google Chrome (`--headless=new --print-to-pdf`).
    HeadlessBrowser(PathBuf),
    /// Silent conversion via LibreOffice `soffice --headless`.
    LibreOffice(PathBuf),
    /// Silent conversion via Microsoft Word on macOS (AppleScript).
    MacMicrosoftWord,
    /// Silent conversion via Microsoft Word on Windows (COM via PowerShell).
    WindowsMicrosoftWord,
    /// Fallback conversion via Typst CLI.
    Typst(PathBuf),
}

impl PdfBackend {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::MacWebKit(_) => "macOS 原生 WebKit",
            Self::HeadlessBrowser(_) => "系统浏览器 Headless",
            Self::LibreOffice(_) => "LibreOffice Headless",
            Self::MacMicrosoftWord => "Microsoft Word (macOS)",
            Self::WindowsMicrosoftWord => "Microsoft Word (Windows COM)",
            Self::Typst(_) => "Typst",
        }
    }
}

fn configure_hidden_command(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn unique_temp_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}_{}_{}", std::process::id(), nanos, seq)
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\` / `\\?\UNC\`) that
/// Chromium/Edge command-line flags (`--user-data-dir`, `--print-to-pdf`) reject.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Probes the host OS for available Office/CLI PDF conversion backends in priority order.
pub fn detect_available_backends() -> Vec<PdfBackend> {
    let mut found = Vec::new();

    #[cfg(windows)]
    let soffice_candidates: &[&str] = &[
        "soffice.exe",
        "soffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
    ];
    #[cfg(not(windows))]
    let soffice_candidates: &[&str] = &[
        "soffice",
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        "/opt/homebrew/bin/soffice",
        "/usr/local/bin/soffice",
    ];

    if let Some(soffice) = find_executable(soffice_candidates) {
        found.push(PdfBackend::LibreOffice(soffice));
    }

    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Microsoft Word.app").exists() {
            found.push(PdfBackend::MacMicrosoftWord);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if has_windows_microsoft_word() {
            found.push(PdfBackend::WindowsMicrosoftWord);
        }
    }

    #[cfg(windows)]
    let typst_candidates: &[&str] = &["typst.exe", "typst"];
    #[cfg(not(windows))]
    let typst_candidates: &[&str] = &["typst", "/opt/homebrew/bin/typst", "/usr/local/bin/typst"];

    if let Some(typst) = find_executable(typst_candidates) {
        found.push(PdfBackend::Typst(typst));
    }

    found
}

/// Converts a self-contained printable HTML document directly into a paginated PDF
/// using ONLY the bundled macOS native WebKit helper (`lmdoc-html2pdf`), with zero
/// dependency on external browsers or Office suites.
#[cfg(target_os = "macos")]
pub fn convert_html_to_pdf_macos_builtin(
    html_path: &Path,
    pdf_path: &Path,
    page: &PageSpecMm,
) -> Result<PdfBackend, PdfError> {
    if let Some(parent) = pdf_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let helper = find_macos_webkit_helper().ok_or_else(|| PdfError::ConversionFailed {
        backend: "macOS 内置 WebKit".to_string(),
        message: "未找到内置 PDF 渲染组件 lmdoc-html2pdf，请确认应用包完整".to_string(),
    })?;
    run_macos_webkit_helper(&helper, html_path, pdf_path, page)?;
    Ok(PdfBackend::MacWebKit(helper))
}

/// Converts a self-contained printable HTML document directly into a paginated PDF
/// without requiring LibreOffice or Microsoft Word.
pub fn convert_html_to_pdf(
    html_path: &Path,
    pdf_path: &Path,
    page: &PageSpecMm,
) -> Result<PdfBackend, PdfError> {
    if let Some(parent) = pdf_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut last_err: Option<PdfError> = None;

    #[cfg(target_os = "macos")]
    {
        if let Some(helper) = find_macos_webkit_helper() {
            match run_macos_webkit_helper(&helper, html_path, pdf_path, page) {
                Ok(()) => return Ok(PdfBackend::MacWebKit(helper)),
                Err(e) => last_err = Some(e),
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    let _ = page;

    for browser in find_headless_browsers() {
        match run_headless_browser(&browser, html_path, pdf_path) {
            Ok(()) => return Ok(PdfBackend::HeadlessBrowser(browser)),
            Err(e) => last_err = Some(e),
        }
    }

    Err(last_err.unwrap_or(PdfError::NoEngineAvailable))
}

#[cfg(target_os = "macos")]
fn find_macos_webkit_helper() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("lmdoc-html2pdf");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn run_macos_webkit_helper(
    helper: &Path,
    html_path: &Path,
    pdf_path: &Path,
    page: &PageSpecMm,
) -> Result<(), PdfError> {
    let mut cmd = Command::new(helper);
    cmd.arg(html_path)
        .arg(pdf_path)
        .arg(format!("{:.2}", page.width_mm))
        .arg(format!("{:.2}", page.height_mm))
        .arg(format!("{:.2}", page.margin_top_mm))
        .arg(format!("{:.2}", page.margin_bottom_mm))
        .arg(format!("{:.2}", page.margin_left_mm))
        .arg(format!("{:.2}", page.margin_right_mm));
    let output = cmd.output()?;
    if !output.status.success() || !is_valid_pdf_file(pdf_path) {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(PdfError::ConversionFailed {
            backend: "macOS 原生 WebKit".to_string(),
            message: if stderr.is_empty() {
                format!("退出码 {:?}", output.status.code())
            } else {
                stderr
            },
        });
    }
    Ok(())
}

/// Returns all detected installed Chromium-based browsers in priority order (deduplicated)
/// so that if one browser fails (e.g., locked/corrupted Edge policy), we automatically fall back.
fn find_headless_browsers() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.is_file() && !found.iter().any(|existing: &PathBuf| existing == &p) {
            found.push(p);
        }
    };

    #[cfg(target_os = "windows")]
    {
        // Prefer Chrome/Brave before Edge for CLI headless fallback because Edge 128-141+
        // can silently exit 0 without generating PDF when Startup Boost / SmartScreen is active.
        let mut candidates: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
        ];
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local);
            candidates.push(base.join(r"Google\Chrome\Application\chrome.exe"));
            candidates.push(base.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
            candidates.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
        }
        for c in candidates {
            push_unique(c);
        }
        for name in ["chrome.exe", "brave.exe", "msedge.exe"] {
            if let Some(p) = resolve_in_path(name) {
                push_unique(p);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ];
        for c in candidates {
            push_unique(PathBuf::from(c));
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        for name in ["google-chrome", "chromium", "chromium-browser", "microsoft-edge"] {
            if let Some(p) = resolve_in_path(name) {
                push_unique(p);
            }
        }
    }

    found
}

pub fn path_to_file_url(path: &Path) -> String {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let cleaned = strip_verbatim_prefix(&abs);
    let normalized = cleaned.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(normalized.len() + 16);
    for b in normalized.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(b as char);
            }
            _ => encoded.push_str(&format!("%{:02X}", b)),
        }
    }
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

pub fn is_valid_pdf_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() < 32 {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    use std::io::Read;
    let mut header = [0u8; 5];
    file.read_exact(&mut header).is_ok() && &header == b"%PDF-"
}

fn run_headless_browser_attempt(
    browser: &Path,
    headless_flag: &str,
    file_url: &str,
    abs_pdf: &Path,
) -> Result<(), PdfError> {
    let token = unique_temp_token();
    let temp_root = strip_verbatim_prefix(&std::env::temp_dir());
    let profile_dir = temp_root.join(format!("lmdoc_pdf_profile_{token}"));
    let staged_pdf = temp_root.join(format!("lmdoc_pdf_out_{token}.pdf"));
    std::fs::create_dir_all(&profile_dir)?;

    let user_data_arg = format!("--user-data-dir={}", profile_dir.display());
    // Edge 128+/141+ on Windows requires forward slashes in `--print-to-pdf=` paths
    #[cfg(windows)]
    let pdf_arg = format!(
        "--print-to-pdf={}",
        staged_pdf.to_string_lossy().replace('\\', "/")
    );
    #[cfg(not(windows))]
    let pdf_arg = format!("--print-to-pdf={}", staged_pdf.display());

    let mut cmd = Command::new(browser);
    cmd.args([
        headless_flag,
        "--disable-gpu",
        "--no-first-run",
        "--no-default-browser-check",
        "--no-pdf-header-footer",
        "--allow-file-access-from-files",
        "--disable-extensions",
        "--disable-background-networking",
        "--disable-sync",
        "--disable-crash-reporter",
        "--disable-features=Translate,msSmartScreenProtection",
        "--metrics-recording-only",
        "--mute-audio",
    ])
    .arg(&user_data_arg)
    .arg(&pdf_arg)
    .arg(file_url);
    configure_hidden_command(&mut cmd);

    let output_res = cmd.output();
    let valid_pdf = is_valid_pdf_file(&staged_pdf);

    let result = match output_res {
        Ok(_) if valid_pdf => {
            // Copy across drives safely (e.g. C:\Temp -> D:\Docs) and verify destination
            if let Some(parent) = abs_pdf.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::copy(&staged_pdf, abs_pdf)?;
            Ok(())
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(PdfError::ConversionFailed {
                backend: format!("系统浏览器 Headless ({headless_flag})"),
                message: if stderr.is_empty() {
                    format!("未生成有效 PDF，退出码 {:?}", output.status.code())
                } else {
                    stderr
                },
            })
        }
        Err(io_err) => Err(PdfError::Io(io_err)),
    };

    // Best-effort cleanup of temp staged PDF and isolated browser profile directory
    let _ = std::fs::remove_file(&staged_pdf);
    let _ = std::fs::remove_dir_all(&profile_dir);

    result
}

fn run_headless_browser(browser: &Path, html_path: &Path, pdf_path: &Path) -> Result<(), PdfError> {
    let abs_pdf = if pdf_path.is_absolute() {
        strip_verbatim_prefix(pdf_path)
    } else {
        strip_verbatim_prefix(&std::env::current_dir()?.join(pdf_path))
    };

    let file_url = path_to_file_url(html_path);

    // Primary: Chromium's modern `--headless=new`; Fallback: legacy `--headless`
    // (handles older Enterprise/LTSC Edge builds and transient startup hiccups).
    let mut last_err = None;
    for flag in ["--headless=new", "--headless"] {
        match run_headless_browser_attempt(browser, flag, &file_url, &abs_pdf) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }

    Err(last_err.unwrap_or(PdfError::NoEngineAvailable))
}

/// Converts an already-generated `.docx` file to `.pdf` using the highest-priority local Office engine.
/// Falls back to the next available backend if an earlier one fails.
pub fn convert_docx_to_pdf(docx_path: &Path, pdf_path: &Path) -> Result<PdfBackend, PdfError> {
    let backends = detect_available_backends();
    let mut last_err: Option<PdfError> = None;
    for backend in backends {
        let res = match &backend {
            PdfBackend::LibreOffice(soffice) => run_libreoffice(soffice, docx_path, pdf_path),
            #[cfg(target_os = "macos")]
            PdfBackend::MacMicrosoftWord => run_mac_word_applescript(docx_path, pdf_path),
            #[cfg(not(target_os = "macos"))]
            PdfBackend::MacMicrosoftWord => continue,
            #[cfg(target_os = "windows")]
            PdfBackend::WindowsMicrosoftWord => run_windows_word_com(docx_path, pdf_path),
            #[cfg(not(target_os = "windows"))]
            PdfBackend::WindowsMicrosoftWord => continue,
            PdfBackend::MacWebKit(_) | PdfBackend::HeadlessBrowser(_) | PdfBackend::Typst(_) => {
                continue
            }
        };
        match res {
            Ok(()) => return Ok(backend),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or(PdfError::NoEngineAvailable))
}

/// Renders a fallback Typst `.typ` source from `Document` + `ThemeSpec` for zero-Office environments.
pub fn emit_typst_source(doc: &Document, theme: &ThemeSpec) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "#set page(paper: \"a4\", margin: (top: {}mm, bottom: {}mm, left: {}mm, right: {}mm))\n",
        theme.paper.margin_top_mm,
        theme.paper.margin_bottom_mm,
        theme.paper.margin_left_mm,
        theme.paper.margin_right_mm
    ));
    out.push_str(&format!(
        "#set text(font: (\"{}\", \"{}\"), size: {}pt)\n\n",
        theme.fonts.body_latin, theme.fonts.body_cjk, theme.body.font_size_pt
    ));

    for block in &doc.content {
        match block {
            lmdoc_ast::BlockNode::Heading { level, content, .. } => {
                let eqs = "=".repeat((*level).clamp(1, 4) as usize);
                out.push_str(&format!(
                    "{eqs} {}\n\n",
                    lmdoc_ast::inlines_to_plain_text(content)
                ));
            }
            lmdoc_ast::BlockNode::Paragraph { content, .. } => {
                out.push_str(&format!("{}\n\n", lmdoc_ast::inlines_to_plain_text(content)));
            }
            lmdoc_ast::BlockNode::MathBlock { latex } => {
                out.push_str(&format!("// LaTeX source: {latex}\n$ {latex} $\n\n"));
            }
            lmdoc_ast::BlockNode::PageBreak => {
                out.push_str("#pagebreak()\n\n");
            }
            _ => {}
        }
    }
    out
}

fn run_libreoffice(soffice: &Path, docx_path: &Path, pdf_path: &Path) -> Result<(), PdfError> {
    let out_dir = pdf_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(out_dir)?;

    let profile_dir = std::env::temp_dir().join(format!("lmdoc_lo_profile_{}", unique_temp_token()));
    let profile_url = path_to_file_url(&profile_dir);

    let mut cmd = Command::new(soffice);
    cmd.arg(format!("-env:UserInstallation={profile_url}"))
        .args(["--headless", "--norestore", "--nolockcheck", "--convert-to", "pdf", "--outdir"])
        .arg(out_dir)
        .arg(docx_path);
    configure_hidden_command(&mut cmd);
    let output = cmd.output();
    let _ = std::fs::remove_dir_all(&profile_dir);
    let output = output?;

    if !output.status.success() {
        return Err(PdfError::ConversionFailed {
            backend: "LibreOffice".to_string(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    // LibreOffice names the output `<docx_stem>.pdf`; rename if caller asked for a custom filename
    if let Some(stem) = docx_path.file_stem() {
        let produced = out_dir.join(format!("{}.pdf", stem.to_string_lossy()));
        if produced != pdf_path && produced.exists() {
            #[cfg(windows)]
            if pdf_path.exists() {
                let _ = std::fs::remove_file(pdf_path);
            }
            std::fs::rename(produced, pdf_path)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn escape_applescript_path(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
fn run_mac_word_applescript(docx_path: &Path, pdf_path: &Path) -> Result<(), PdfError> {
    let abs_docx = std::fs::canonicalize(docx_path)?;
    let abs_pdf = if pdf_path.is_absolute() {
        pdf_path.to_path_buf()
    } else {
        std::env::current_dir()?.join(pdf_path)
    };
    let safe_docx = escape_applescript_path(&abs_docx);
    let safe_pdf = escape_applescript_path(&abs_pdf);
    let script = format!(
        r#"tell application "Microsoft Word"
            open POSIX file "{docx}"
            set theDoc to active document
            save as theDoc file name POSIX file "{pdf}" file format format PDF
            close theDoc saving no
        end tell"#,
        docx = safe_docx,
        pdf = safe_pdf,
    );
    let output = Command::new("osascript").args(["-e", &script]).output()?;
    if !output.status.success() {
        return Err(PdfError::ConversionFailed {
            backend: "Microsoft Word".to_string(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn has_windows_microsoft_word() -> bool {
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-Command",
        "if (Test-Path 'HKLM:\\SOFTWARE\\Classes\\Word.Application') { exit 0 } else { exit 1 }",
    ]);
    configure_hidden_command(&mut cmd);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn escape_ps_path(path: &Path) -> String {
    let cleaned = strip_verbatim_prefix(path);
    cleaned
        .to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\'', "''")
}

#[cfg(target_os = "windows")]
fn run_windows_word_com(docx_path: &Path, pdf_path: &Path) -> Result<(), PdfError> {
    let abs_docx = std::fs::canonicalize(docx_path)?;
    let abs_pdf = if pdf_path.is_absolute() {
        pdf_path.to_path_buf()
    } else {
        std::env::current_dir()?.join(pdf_path)
    };
    if let Some(parent) = abs_pdf.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let safe_docx = escape_ps_path(&abs_docx);
    let safe_pdf = escape_ps_path(&abs_pdf);
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $word = New-Object -ComObject Word.Application; \
         $word.Visible = $false; \
         $doc = $null; \
         try {{ \
           $doc = $word.Documents.Open('{safe_docx}', $false, $true); \
           $doc.ExportAsFixedFormat('{safe_pdf}', 17); \
         }} finally {{ \
           if ($doc -ne $null) {{ $doc.Close($false) }}; \
           $word.Quit(); \
         }}"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-Sta", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]);
    configure_hidden_command(&mut cmd);
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(PdfError::ConversionFailed {
            backend: "Microsoft Word (Windows COM)".to_string(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(())
}

/// Pure-Rust cross-platform executable lookup (replaces Unix-only `which`).
fn resolve_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        if Path::new(name).extension().is_none() {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{name}.{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

fn find_executable(candidates: &[&str]) -> Option<PathBuf> {
    for c in candidates {
        let resolved = if Path::new(c).is_absolute() {
            let p = PathBuf::from(c);
            if p.is_file() { Some(p) } else { None }
        } else {
            resolve_in_path(c)
        };

        // Verify the binary/wrapper actually launches (filters out stale Homebrew wrappers)
        if let Some(bin) = resolved {
            let mut cmd = Command::new(&bin);
            cmd.arg("--version");
            configure_hidden_command(&mut cmd);
            if cmd
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
            {
                return Some(bin);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_windows_verbatim_prefixes_cleanly() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Users\demo\out.pdf")),
            PathBuf::from(r"C:\Users\demo\out.pdf")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\out.pdf")),
            PathBuf::from(r"\\server\share\out.pdf")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new("/tmp/out.pdf")),
            PathBuf::from("/tmp/out.pdf")
        );
    }

    #[test]
    fn unique_temp_tokens_do_not_collide() {
        let a = unique_temp_token();
        let b = unique_temp_token();
        assert_ne!(a, b);
    }

    #[test]
    fn validates_pdf_magic_header_and_min_size() {
        let tmp = std::env::temp_dir().join(format!("lmdoc_pdf_test_{}.pdf", unique_temp_token()));
        std::fs::write(&tmp, b"not a pdf").unwrap();
        assert!(!is_valid_pdf_file(&tmp));

        let valid = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n%%EOF\n";
        std::fs::write(&tmp, valid).unwrap();
        assert!(is_valid_pdf_file(&tmp));
        let _ = std::fs::remove_file(&tmp);
    }
}
