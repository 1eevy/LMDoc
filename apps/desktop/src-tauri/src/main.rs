#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Tauri 2 desktop IPC bridge exposing LMDoc's Rust core crates to the ProseMirror A4 webview.

use lmdoc_ast::{BlockNode, Document};
use lmdoc_cleaner::{CleanOptions, CleanStats, ClipboardInput, clean_clipboard};
use lmdoc_docx::media::{decode_base64, inspect_image_dimensions};
use lmdoc_docx::{DocxOptions, compile_to_file};
use lmdoc_pdf::PageSpecMm;
use lmdoc_theme::{ThemeSpec, builtin_presets, load_preset};
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Manager;

type PreloadHandle = std::thread::JoinHandle<Result<OpenTextResponse, String>>;

static MAIN_WINDOW_SHOWN: AtomicBool = AtomicBool::new(false);
static FRONTEND_READY: AtomicBool = AtomicBool::new(false);
static PENDING_OPEN_FILES: OnceLock<Mutex<Vec<PreloadHandle>>> = OnceLock::new();

fn pending_open_files() -> &'static Mutex<Vec<PreloadHandle>> {
    PENDING_OPEN_FILES.get_or_init(|| Mutex::new(Vec::new()))
}

fn reveal_main_window(window: &tauri::WebviewWindow) {
    if !MAIN_WINDOW_SHOWN.swap(true, Ordering::SeqCst) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[tauri::command]
fn show_main_window(window: tauri::WebviewWindow) {
    reveal_main_window(&window);
}

#[derive(Serialize)]
struct CleanPasteResponse {
    document: Document,
    normalized_markdown: String,
    stats: CleanStats,
}

#[derive(Serialize)]
struct ThemeBundle {
    spec: ThemeSpec,
    css: String,
}

#[derive(Serialize)]
struct ThemeListItem {
    spec: ThemeSpec,
    is_builtin: bool,
    is_customized: bool,
}

#[derive(Serialize)]
struct ExportResponse {
    cancelled: bool,
    docx_path: Option<String>,
}

#[derive(Serialize)]
struct ExportPdfResponse {
    cancelled: bool,
    pdf_path: Option<String>,
    pdf_backend: Option<String>,
}

#[derive(Serialize)]
struct SaveTextResponse {
    cancelled: bool,
    path: Option<String>,
}

#[derive(Serialize, Clone)]
struct OpenTextResponse {
    cancelled: bool,
    path: Option<String>,
    filename: Option<String>,
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    document: Option<Document>,
}

fn default_export_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_path = PathBuf::from(&home);
        let downloads = home_path.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        return home_path;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

const MAX_OPEN_TEXT_BYTES: u64 = 50 * 1024 * 1024;

#[cfg(target_os = "macos")]
fn escape_applescript_str(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[cfg(target_os = "windows")]
fn escape_powershell_single_quoted(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\'', "''")
}

/// Atomically writes UTF-8 text to `target`, handling Windows' refusal to overwrite via `rename`.
fn atomic_write_string(target: &std::path::Path, content: &str) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let file_name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "lmdoc.tmp".to_string());
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(".{file_name}.lmdoc_tmp_{pid}_{nanos}");
    let tmp_path = target.with_file_name(tmp_name);
    if let Err(e) = std::fs::write(&tmp_path, content) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("写入临时文件失败: {e}"));
    }

    #[cfg(windows)]
    {
        if target.exists() {
            let bak_name = format!(".{file_name}.lmdoc_bak_{pid}_{nanos}");
            let bak_path = target.with_file_name(bak_name);
            if let Err(e) = std::fs::rename(target, &bak_path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("备份原文件失败: {e}"));
            }
            if let Err(e) = std::fs::rename(&tmp_path, target) {
                let _ = std::fs::rename(&bak_path, target);
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("保存文件失败: {e}"));
            }
            let _ = std::fs::remove_file(&bak_path);
            return Ok(());
        }
    }

    if let Err(e) = std::fs::rename(&tmp_path, target) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("保存文件失败: {e}"));
    }
    Ok(())
}

/// Opens a native macOS Finder Save dialog starting in `~/Downloads`.
/// Returns `Ok(Some(path))` if user chose a location, `Ok(None)` if user cancelled.
#[cfg(target_os = "macos")]
fn pick_save_path_native(prompt: &str, default_name: &str) -> Result<Option<PathBuf>, String> {
    let safe_prompt = escape_applescript_str(prompt);
    let safe_name = escape_applescript_str(default_name);
    let script = format!(
        "POSIX path of (choose file name with prompt \"{safe_prompt}\" default name \"{safe_name}\" default location (path to downloads folder))"
    );
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&script)
        .output()
        .map_err(|e| format!("无法调用系统保存对话框: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.to_lowercase().contains("cancel") {
            return Ok(None);
        }
        // Fallback to ~/Downloads if osascript UI is unavailable (e.g. headless run)
        return Ok(Some(default_export_dir().join(default_name)));
    }

    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if chosen.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(chosen)))
}

/// Opens a native Windows SaveFileDialog via hidden STA PowerShell (zero extra dependencies).
#[cfg(target_os = "windows")]
fn pick_save_path_native(prompt: &str, default_name: &str) -> Result<Option<PathBuf>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let safe_prompt = escape_powershell_single_quoted(prompt);
    let safe_name = escape_powershell_single_quoted(default_name);
    let init_dir = escape_powershell_single_quoted(&default_export_dir().to_string_lossy());
    let script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.SaveFileDialog; \
         $d.Title = '{safe_prompt}'; \
         $d.FileName = '{safe_name}'; \
         $d.InitialDirectory = '{init_dir}'; \
         $d.Filter = 'All Files (*.*)|*.*'; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}"
    );

    let output = Command::new("powershell")
        .args(["-Sta", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("无法调用 Windows 保存对话框: {e}"))?;

    if !output.status.success() {
        return Ok(Some(default_export_dir().join(default_name)));
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if chosen.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(chosen)))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn pick_save_path_native(_prompt: &str, default_name: &str) -> Result<Option<PathBuf>, String> {
    Ok(Some(default_export_dir().join(default_name)))
}

#[cfg(target_os = "macos")]
fn pick_open_path_native(prompt: &str) -> Result<Option<PathBuf>, String> {
    let safe_prompt = escape_applescript_str(prompt);
    let script = format!("POSIX path of (choose file with prompt \"{safe_prompt}\")");
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&script)
        .output()
        .map_err(|e| format!("无法调用系统文件选择对话框: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.to_lowercase().contains("cancel") {
            return Ok(None);
        }
        return Err(format!("打开文件对话框失败: {}", stderr.trim()));
    }

    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if chosen.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(chosen)))
}

/// Opens a native Windows OpenFileDialog via hidden STA PowerShell.
#[cfg(target_os = "windows")]
fn pick_open_path_native(prompt: &str) -> Result<Option<PathBuf>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let safe_prompt = escape_powershell_single_quoted(prompt);
    let init_dir = escape_powershell_single_quoted(&default_export_dir().to_string_lossy());
    let script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.OpenFileDialog; \
         $d.Title = '{safe_prompt}'; \
         $d.InitialDirectory = '{init_dir}'; \
         $d.Filter = 'Markdown / 文本文件 (*.md;*.markdown;*.txt;*.html;*.htm)|*.md;*.markdown;*.txt;*.html;*.htm|所有文件 (*.*)|*.*'; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}"
    );

    let output = Command::new("powershell")
        .args(["-Sta", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("无法调用 Windows 文件选择对话框: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("打开文件对话框失败: {}", stderr.trim()));
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if chosen.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(chosen)))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn pick_open_path_native(_prompt: &str) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

#[tauri::command]
async fn clean_paste(
    plain: String,
    html: Option<String>,
    options: CleanOptions,
) -> Result<CleanPasteResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let input = ClipboardInput::from_clipboard(plain, html);
        let result = clean_clipboard(&input, &options);
        Ok(CleanPasteResponse {
            document: result.document,
            normalized_markdown: result.normalized_markdown,
            stats: result.stats,
        })
    })
    .await
    .map_err(|e| format!("清洗任务异常中断: {e}"))?
}

#[tauri::command]
async fn purify_ast(mut document: Document) -> Result<Document, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut stats = CleanStats::default();
        lmdoc_cleaner::stage5_semantics::purify_inline_codes(&mut document, &mut stats);
        Ok(document)
    })
    .await
    .map_err(|e| format!("文档净化异常中断: {e}"))?
}

#[tauri::command]
fn print_document(window: tauri::WebviewWindow) -> Result<(), String> {
    window
        .print()
        .map_err(|e| format!("调用系统打印面板失败: {e}"))
}

fn user_themes_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("LMDoc")
                .join("themes.json");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("LMDoc").join("themes.json");
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(home).join(".lmdoc").join("themes.json");
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("lmdoc")
                .join("themes.json");
        }
    }
    PathBuf::from("lmdoc_themes.json")
}

fn is_builtin_theme_id(id: &str) -> bool {
    matches!(id, "academic" | "official" | "tech_report")
}

fn load_user_themes() -> Vec<ThemeSpec> {
    let path = user_themes_path();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<ThemeSpec>>(&raw).unwrap_or_default()
}

fn save_user_themes(themes: &[ThemeSpec]) -> Result<(), String> {
    let path = user_themes_path();
    let json = serde_json::to_string_pretty(themes)
        .map_err(|e| format!("序列化主题配置失败: {e}"))?;
    atomic_write_string(&path, &json)
}

fn normalize_hex_color(raw: &str, fallback: &str) -> String {
    let cleaned = raw.trim().trim_start_matches('#');
    if cleaned.len() == 6 && cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        cleaned.to_ascii_uppercase()
    } else {
        fallback.to_string()
    }
}

fn sanitize_theme_spec(mut spec: ThemeSpec) -> Result<ThemeSpec, String> {
    spec.id = spec.id.trim().to_string();
    spec.name = spec.name.trim().to_string();
    spec.description = spec.description.trim().to_string();
    if spec.id.is_empty() {
        return Err("主题 ID 不能为空".to_string());
    }
    if spec.name.is_empty() {
        return Err("主题名称不能为空".to_string());
    }
    spec.paper.width_mm = spec.paper.width_mm.clamp(100.0, 450.0);
    spec.paper.height_mm = spec.paper.height_mm.clamp(100.0, 600.0);
    spec.paper.margin_top_mm = spec.paper.margin_top_mm.clamp(5.0, 80.0);
    spec.paper.margin_bottom_mm = spec.paper.margin_bottom_mm.clamp(5.0, 80.0);
    spec.paper.margin_left_mm = spec.paper.margin_left_mm.clamp(5.0, 80.0);
    spec.paper.margin_right_mm = spec.paper.margin_right_mm.clamp(5.0, 80.0);

    spec.body.font_size_pt = spec.body.font_size_pt.clamp(6.0, 48.0);
    spec.body.line_height_multiple = spec.body.line_height_multiple.clamp(0.8, 3.5);
    spec.body.first_line_indent_chars = spec.body.first_line_indent_chars.clamp(0.0, 8.0);
    spec.body.space_after_pt = spec.body.space_after_pt.clamp(0.0, 72.0);
    spec.body.text_color_hex = normalize_hex_color(&spec.body.text_color_hex, "1A1A1A");

    for (idx, h) in spec.headings.iter_mut().enumerate() {
        h.level = (idx + 1) as u8;
        h.font_size_pt = h.font_size_pt.clamp(8.0, 72.0);
        h.space_before_pt = h.space_before_pt.clamp(0.0, 72.0);
        h.space_after_pt = h.space_after_pt.clamp(0.0, 72.0);
        h.color_hex = normalize_hex_color(&h.color_hex, "111111");
    }

    spec.table.font_size_pt = spec.table.font_size_pt.clamp(6.0, 36.0);
    spec.table.border_color_hex = normalize_hex_color(&spec.table.border_color_hex, "000000");
    spec.table.header_fill_hex = spec
        .table
        .header_fill_hex
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| normalize_hex_color(s, "F2F2F2"));

    spec.code.font_size_pt = spec.code.font_size_pt.clamp(6.0, 36.0);
    spec.code.background_hex = normalize_hex_color(&spec.code.background_hex, "F6F8FA");
    spec.code.border_hex = normalize_hex_color(&spec.code.border_hex, "D0D7DE");
    Ok(spec)
}

fn resolve_theme(preset_id: &str) -> Result<ThemeSpec, String> {
    if let Some(custom) = load_user_themes().into_iter().find(|t| t.id == preset_id) {
        return Ok(custom);
    }
    load_preset(preset_id).map_err(|e| e.to_string())
}

fn build_theme_list() -> Vec<ThemeListItem> {
    let user_themes = load_user_themes();
    let mut out = Vec::new();
    for builtin in builtin_presets() {
        if let Some(override_spec) = user_themes.iter().find(|t| t.id == builtin.id) {
            out.push(ThemeListItem {
                spec: override_spec.clone(),
                is_builtin: true,
                is_customized: true,
            });
        } else {
            out.push(ThemeListItem {
                spec: builtin,
                is_builtin: true,
                is_customized: false,
            });
        }
    }
    for custom in user_themes {
        if !is_builtin_theme_id(&custom.id) {
            out.push(ThemeListItem {
                spec: custom,
                is_builtin: false,
                is_customized: false,
            });
        }
    }
    out
}

#[tauri::command]
fn list_themes() -> Result<Vec<ThemeListItem>, String> {
    Ok(build_theme_list())
}

#[tauri::command]
fn get_theme_bundle(preset_id: String) -> Result<ThemeBundle, String> {
    let spec = resolve_theme(&preset_id)?;
    let css = spec.to_css();
    Ok(ThemeBundle { spec, css })
}

#[tauri::command]
fn save_theme(spec: ThemeSpec) -> Result<ThemeBundle, String> {
    let clean = sanitize_theme_spec(spec)?;
    let mut user_themes = load_user_themes();
    if let Some(existing) = user_themes.iter_mut().find(|t| t.id == clean.id) {
        *existing = clean.clone();
    } else {
        user_themes.push(clean.clone());
    }
    save_user_themes(&user_themes)?;
    let css = clean.to_css();
    Ok(ThemeBundle { spec: clean, css })
}

#[tauri::command]
fn delete_or_reset_theme(theme_id: String) -> Result<Vec<ThemeListItem>, String> {
    let mut user_themes = load_user_themes();
    user_themes.retain(|t| t.id != theme_id);
    save_user_themes(&user_themes)?;
    Ok(build_theme_list())
}

#[cfg(target_os = "windows")]
fn render_html_to_pdf_webview2(
    app: &tauri::AppHandle,
    html_path: &std::path::Path,
    pdf_path: &std::path::Path,
    page: &PageSpecMm,
) -> Result<(), String> {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    use std::time::Duration;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment6, ICoreWebView2_7,
    };
    use webview2_com::{NavigationCompletedEventHandler, PrintToPdfCompletedHandler, take_pwstr};
    use windows_core::{BOOL, HSTRING, Interface, PWSTR};

    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let label = format!("lmdoc-pdf-worker-{pid}-{nanos}");
    let temp_root = lmdoc_pdf::strip_verbatim_prefix(&std::env::temp_dir());
    let staged_pdf = temp_root.join(format!("lmdoc_wv2_out_{pid}_{nanos}.pdf"));

    let blank_url = tauri::Url::parse("about:blank")
        .map_err(|e| format!("初始化内置 WebView2 空白页失败: {e}"))?;
    let build_worker = |worker_label: &str, isolated_profile: Option<PathBuf>| {
        let mut builder = tauri::WebviewWindowBuilder::new(
            app,
            worker_label,
            tauri::WebviewUrl::External(blank_url.clone()),
        )
        .title("LMDoc PDF Renderer")
        .visible(false)
        .skip_taskbar(true)
        .decorations(false)
        .inner_size(794.0, 1123.0);
        if let Some(args) = app
            .config()
            .app
            .windows
            .first()
            .and_then(|w| w.additional_browser_args.as_deref())
        {
            builder = builder.additional_browser_args(args);
        }
        if let Some(profile_dir) = isolated_profile {
            builder = builder.data_directory(profile_dir);
        }
        builder.build()
    };

    let win = match build_worker(&label, None) {
        Ok(w) => w,
        Err(first_err) => {
            // Fallback to a dedicated WebView2 user-data directory if the shared
            // environment rejects options with ERROR_INVALID_STATE (0x8007139F).
            let fallback_label = format!("{label}-iso");
            let fallback_profile = temp_root.join("lmdoc_wv2_pdf_profile");
            build_worker(&fallback_label, Some(fallback_profile))
                .map_err(|e| format!("创建内置 WebView2 渲染窗口失败: {first_err}；隔离重试亦失败: {e}"))?
        }
    };

    let file_url = lmdoc_pdf::path_to_file_url(html_path);

    // Phase 1: Navigate the hidden WebView2 worker to our self-contained local HTML file
    let (nav_tx, nav_rx) = mpsc::channel::<Result<(), String>>();
    let nav_tx_outer = nav_tx.clone();
    let nav_dispatch = win.with_webview(move |webview| unsafe {
        let controller = webview.controller();
        let core = match controller.CoreWebView2() {
            Ok(c) => c,
            Err(e) => {
                let _ = nav_tx_outer.send(Err(format!("获取 CoreWebView2 失败: {e}")));
                return;
            }
        };

        let done = Arc::new(AtomicBool::new(false));
        let token_holder: Arc<Mutex<i64>> = Arc::new(Mutex::new(0));
        let token_for_cb = token_holder.clone();
        let tx_cb = nav_tx_outer.clone();

        let nav_handler = NavigationCompletedEventHandler::create(Box::new(
            move |sender, args| -> windows_core::Result<()> {
                let Some(wv) = sender else {
                    return Ok(());
                };
                let mut raw_src = PWSTR::null();
                if wv.Source(&mut raw_src).is_ok() {
                    let src_str = take_pwstr(raw_src);
                    if !src_str.to_ascii_lowercase().starts_with("file://") {
                        return Ok(());
                    }
                }
                if done.swap(true, Ordering::SeqCst) {
                    return Ok(());
                }
                if let Ok(tok) = token_for_cb.lock() {
                    if *tok != 0 {
                        let _ = wv.remove_NavigationCompleted(*tok);
                    }
                }
                if let Some(a) = args {
                    let mut ok = BOOL(0);
                    if a.IsSuccess(&mut ok).is_ok() && !ok.as_bool() {
                        let _ = tx_cb.send(Err("内置 WebView2 加载导出页面失败".to_string()));
                        return Ok(());
                    }
                }
                let _ = tx_cb.send(Ok(()));
                Ok(())
            },
        ));

        let mut token: i64 = 0;
        if let Err(e) = core.add_NavigationCompleted(&nav_handler, &mut token) {
            let _ = nav_tx_outer.send(Err(format!("注册 WebView2 导航回调失败: {e}")));
            return;
        }
        if let Ok(mut guard) = token_holder.lock() {
            *guard = token;
        }

        let nav_url = HSTRING::from(&file_url);
        if let Err(e) = core.Navigate(&nav_url) {
            let _ = nav_tx_outer.send(Err(format!("WebView2 加载导出 HTML 失败: {e}")));
        }
    });

    if let Err(e) = nav_dispatch {
        let _ = win.destroy();
        let _ = std::fs::remove_file(&staged_pdf);
        return Err(format!("访问内置 WebView2 实例失败: {e}"));
    }

    match nav_rx.recv_timeout(Duration::from_secs(20)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            let _ = win.destroy();
            let _ = std::fs::remove_file(&staged_pdf);
            return Err(e);
        }
        Err(_) => {
            let _ = win.destroy();
            let _ = std::fs::remove_file(&staged_pdf);
            return Err("内置 WebView2 加载导出页面超时（20s）".to_string());
        }
    }

    // Allow inline data-URI KaTeX WOFF2 fonts & print layout to settle off the UI thread
    std::thread::sleep(Duration::from_millis(150));

    // Phase 2: Invoke native WebView2 ICoreWebView2_7::PrintToPdf silently
    let staged_pdf_str = staged_pdf.to_string_lossy().to_string();
    let page_spec = *page;
    let (pdf_tx, pdf_rx) = mpsc::channel::<Result<(), String>>();
    let pdf_tx_outer = pdf_tx.clone();

    let print_dispatch = win.with_webview(move |webview| unsafe {
        let controller = webview.controller();
        let env = webview.environment();
        let core = match controller.CoreWebView2() {
            Ok(c) => c,
            Err(e) => {
                let _ = pdf_tx_outer.send(Err(format!("获取 CoreWebView2 失败: {e}")));
                return;
            }
        };
        let wv7: ICoreWebView2_7 = match core.cast() {
            Ok(v) => v,
            Err(e) => {
                let _ = pdf_tx_outer.send(Err(format!("当前 WebView2 版本不支持 PrintToPdf: {e}")));
                return;
            }
        };
        let env6: ICoreWebView2Environment6 = match env.cast() {
            Ok(v) => v,
            Err(e) => {
                let _ = pdf_tx_outer
                    .send(Err(format!("当前 WebView2 不支持 CreatePrintSettings: {e}")));
                return;
            }
        };
        let settings = match env6.CreatePrintSettings() {
            Ok(s) => s,
            Err(e) => {
                let _ = pdf_tx_outer.send(Err(format!("创建 WebView2 打印配置失败: {e}")));
                return;
            }
        };
        let _ = settings.SetPageWidth(page_spec.width_mm / 25.4);
        let _ = settings.SetPageHeight(page_spec.height_mm / 25.4);
        let _ = settings.SetMarginTop(page_spec.margin_top_mm / 25.4);
        let _ = settings.SetMarginBottom(page_spec.margin_bottom_mm / 25.4);
        let _ = settings.SetMarginLeft(page_spec.margin_left_mm / 25.4);
        let _ = settings.SetMarginRight(page_spec.margin_right_mm / 25.4);
        let _ = settings.SetShouldPrintBackgrounds(true);
        let _ = settings.SetShouldPrintHeaderAndFooter(false);

        let out_wstr = HSTRING::from(&staged_pdf_str);
        let tx_done = pdf_tx_outer.clone();
        let print_handler = PrintToPdfCompletedHandler::create(Box::new(
            move |err, is_success| -> windows_core::Result<()> {
                match err {
                    Ok(()) if is_success => {
                        let _ = tx_done.send(Ok(()));
                    }
                    Ok(()) => {
                        let _ = tx_done.send(Err(
                            "内置 WebView2 PrintToPdf 返回 isSuccessful=false".to_string(),
                        ));
                    }
                    Err(e) => {
                        let _ = tx_done.send(Err(format!("内置 WebView2 PrintToPdf 失败: {e}")));
                    }
                }
                Ok(())
            },
        ));

        if let Err(e) = wv7.PrintToPdf(&out_wstr, &settings, &print_handler) {
            let _ = pdf_tx_outer.send(Err(format!("调用内置 WebView2 PrintToPdf 失败: {e}")));
        }
    });

    if let Err(e) = print_dispatch {
        let _ = win.destroy();
        let _ = std::fs::remove_file(&staged_pdf);
        return Err(format!("调度内置 WebView2 打印失败: {e}"));
    }

    let wait_res = match pdf_rx.recv_timeout(Duration::from_secs(30)) {
        Ok(res) => res,
        Err(_) => Err("内置 WebView2 PDF 渲染超时（30s）".to_string()),
    };

    let _ = win.destroy();

    let final_res = match wait_res {
        Ok(()) if lmdoc_pdf::is_valid_pdf_file(&staged_pdf) => {
            if let Some(parent) = pdf_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            std::fs::copy(&staged_pdf, pdf_path)
                .map(|_| ())
                .map_err(|e| format!("保存 PDF 文件失败: {e}"))
        }
        Ok(()) => Err("内置 WebView2 未生成有效的 PDF 文件".to_string()),
        Err(e) => Err(e),
    };

    let _ = std::fs::remove_file(&staged_pdf);
    final_res
}

fn render_html_string_to_pdf(
    app: &tauri::AppHandle,
    html: &str,
    pdf_path: &std::path::Path,
    theme: &ThemeSpec,
) -> Result<String, String> {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_html = std::env::temp_dir().join(format!("lmdoc_export_{pid}_{nanos}.html"));
    std::fs::write(&tmp_html, html).map_err(|e| format!("写入临时 HTML 失败: {e}"))?;
    let page = PageSpecMm::from_theme(theme);

    #[cfg(target_os = "windows")]
    let res = render_html_to_pdf_webview2(app, &tmp_html, pdf_path, &page)
        .map(|()| "内置 WebView2 引擎".to_string());

    #[cfg(target_os = "macos")]
    let res = {
        let _ = app;
        lmdoc_pdf::convert_html_to_pdf_macos_builtin(&tmp_html, pdf_path, &page)
            .map(|b| b.display_name().to_string())
            .map_err(|e| e.to_string())
    };

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let res = {
        let _ = app;
        lmdoc_pdf::convert_html_to_pdf(&tmp_html, pdf_path, &page)
            .map(|b| b.display_name().to_string())
            .map_err(|e| e.to_string())
    };

    let _ = std::fs::remove_file(&tmp_html);
    res
}

#[tauri::command]
async fn export_pdf(
    app: tauri::AppHandle,
    html: String,
    preset_id: String,
    output_path: Option<String>,
) -> Result<ExportPdfResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let theme = resolve_theme(&preset_id)?;
        let default_name = match output_path {
            Some(ref raw) if !raw.trim().is_empty() => {
                let p = PathBuf::from(raw.trim());
                if p.is_absolute() {
                    let backend = render_html_string_to_pdf(&app, &html, &p, &theme)?;
                    return Ok(ExportPdfResponse {
                        cancelled: false,
                        pdf_path: Some(p.display().to_string()),
                        pdf_backend: Some(backend),
                    });
                }
                raw.trim().to_string()
            }
            _ => format!("LMDoc_{preset_id}.pdf"),
        };

        let Some(mut pdf_path) = pick_save_path_native("选择导出 PDF 文档位置", &default_name)?
        else {
            return Ok(ExportPdfResponse {
                cancelled: true,
                pdf_path: None,
                pdf_backend: None,
            });
        };

        if pdf_path.extension().and_then(|e| e.to_str()) != Some("pdf") {
            pdf_path.set_extension("pdf");
        }

        let backend = render_html_string_to_pdf(&app, &html, &pdf_path, &theme)?;
        Ok(ExportPdfResponse {
            cancelled: false,
            pdf_path: Some(pdf_path.display().to_string()),
            pdf_backend: Some(backend),
        })
    })
    .await
    .map_err(|e| format!("导出 PDF 任务异常中断: {e}"))?
}

const IMAGE_CACHE_SCHEME: &str = "lmdoc-cache://";
const MAX_CACHED_IMAGE_BYTES: usize = 25 * 1024 * 1024;

#[derive(Serialize)]
struct CachedImagePayload {
    mime: String,
    base64: String,
}

fn image_cache_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("LMDoc")
                .join("images");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("LMDoc").join("images");
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(home).join(".lmdoc").join("images");
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("lmdoc")
                .join("images");
        }
    }
    std::env::temp_dir().join("lmdoc_images")
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Evicts cached images older than 30 days and enforces a 300 MB soft cap (oldest-first)
/// so the local image cache never grows unboundedly across long-term desktop usage.
fn prune_image_cache_background() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(5));
        const MAX_AGE_SECS: u64 = 30 * 24 * 3600;
        const MAX_TOTAL_BYTES: u64 = 300 * 1024 * 1024;
        let dir = image_cache_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let now = std::time::SystemTime::now();
        let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        let mut total_bytes: u64 = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(now);
            let age = now.duration_since(modified).map(|d| d.as_secs()).unwrap_or(0);
            if age > MAX_AGE_SECS {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            let len = meta.len();
            total_bytes = total_bytes.saturating_add(len);
            files.push((path, len, modified));
        }
        if total_bytes > MAX_TOTAL_BYTES {
            files.sort_by_key(|(_, _, m)| *m);
            for (path, len, _) in files {
                if total_bytes <= MAX_TOTAL_BYTES {
                    break;
                }
                if std::fs::remove_file(&path).is_ok() {
                    total_bytes = total_bytes.saturating_sub(len);
                }
            }
        }
    });
}

fn sanitize_cache_filename(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.len() > 128
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    Some(name.to_string())
}

fn store_bytes_in_image_cache(bytes: &[u8], fallback_ext: &str) -> Result<String, String> {
    if bytes.is_empty() {
        return Err("图片数据为空".to_string());
    }
    if bytes.len() > MAX_CACHED_IMAGE_BYTES {
        return Err(format!(
            "图片过大（{:.1} MB），单张上限 25 MB",
            bytes.len() as f64 / (1024.0 * 1024.0)
        ));
    }
    let ext = inspect_image_dimensions(bytes)
        .map(|(detected, _, _)| detected)
        .unwrap_or(match fallback_ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => "jpg",
            "gif" => "gif",
            "webp" => "webp",
            _ => "png",
        });
    let dir = image_cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建图片缓存目录失败: {e}"))?;
    let hash = fnv1a_64(bytes);
    let filename = format!("img_{hash:016x}_{}.{ext}", bytes.len());
    let target = dir.join(&filename);
    if !target.exists() {
        std::fs::write(&target, bytes).map_err(|e| format!("写入图片缓存失败: {e}"))?;
    }
    Ok(format!("{IMAGE_CACHE_SCHEME}{filename}"))
}

fn resolve_cache_uri_to_path(cache_uri: &str) -> Option<PathBuf> {
    let raw = cache_uri.strip_prefix(IMAGE_CACHE_SCHEME)?;
    let safe = sanitize_cache_filename(raw)?;
    let path = image_cache_dir().join(safe);
    if path.is_file() { Some(path) } else { None }
}

fn fetch_remote_image_to_cache(url: &str) -> Option<PathBuf> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return None;
    }
    let dir = image_cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    let url_hash = fnv1a_64(trimmed.as_bytes());
    for ext in ["png", "jpg", "webp", "gif"] {
        let existing = dir.join(format!("web_{url_hash:016x}.{ext}"));
        if existing.is_file() {
            return Some(existing);
        }
    }

    let mut cmd = {
        #[cfg(target_os = "macos")]
        {
            Command::new("/usr/bin/curl")
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut c = Command::new("curl.exe");
            c.creation_flags(CREATE_NO_WINDOW);
            c
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Command::new("curl")
        }
    };

    let output = cmd
        .args([
            "-fsSL",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-redirs",
            "5",
            "--max-time",
            "15",
            "--max-filesize",
            "20971520",
            "-A",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
            "--",
            trimmed,
        ])
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let bytes = output.stdout;
    let (ext, _, _) = inspect_image_dimensions(&bytes)?;
    let target = dir.join(format!("web_{url_hash:016x}.{ext}"));
    // Atomic write via unique temp file so concurrent workers never read partial cache files
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".web_{url_hash:016x}.{pid}_{nanos}.tmp"));
    if std::fs::write(&tmp, &bytes).is_ok() {
        if std::fs::rename(&tmp, &target).is_err() {
            let _ = std::fs::remove_file(&tmp);
            if !target.is_file() {
                std::fs::write(&target, &bytes).ok()?;
            }
        }
        Some(target)
    } else {
        let _ = std::fs::remove_file(&tmp);
        None
    }
}

fn collect_remote_image_urls(blocks: &[BlockNode], out: &mut std::collections::BTreeSet<String>) {
    for block in blocks {
        match block {
            BlockNode::Figure { src: Some(src_str), .. } => {
                let trimmed = src_str.trim();
                if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                    out.insert(trimmed.to_string());
                }
            }
            BlockNode::Blockquote { content } | BlockNode::Callout { content, .. } => {
                collect_remote_image_urls(content, out);
            }
            BlockNode::BulletList { items } | BlockNode::OrderedList { items, .. } => {
                for item in items {
                    collect_remote_image_urls(&item.content, out);
                }
            }
            _ => {}
        }
    }
}

fn fetch_remote_images_parallel(urls: Vec<String>) -> std::collections::HashMap<String, PathBuf> {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    if urls.is_empty() {
        return HashMap::new();
    }
    const MAX_CONCURRENT_FETCHES: usize = 6;
    let worker_count = urls.len().min(MAX_CONCURRENT_FETCHES);
    let queue = Mutex::new(VecDeque::from(urls));
    let results = Mutex::new(HashMap::new());

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            s.spawn(|| loop {
                let next_url = {
                    let Ok(mut guard) = queue.lock() else {
                        break;
                    };
                    guard.pop_front()
                };
                let Some(url) = next_url else {
                    break;
                };
                if let Some(local_path) = fetch_remote_image_to_cache(&url) {
                    if let Ok(mut map) = results.lock() {
                        map.insert(url, local_path);
                    }
                }
            });
        }
    });

    results.into_inner().unwrap_or_default()
}

fn apply_resolved_images(
    blocks: &mut [BlockNode],
    remote_map: &std::collections::HashMap<String, PathBuf>,
) {
    for block in blocks {
        match block {
            BlockNode::Figure { src: Some(src_str), .. } => {
                if src_str.starts_with(IMAGE_CACHE_SCHEME) {
                    if let Some(local_path) = resolve_cache_uri_to_path(src_str) {
                        *src_str = local_path.to_string_lossy().to_string();
                    }
                } else {
                    let trimmed = src_str.trim();
                    if let Some(local_path) = remote_map.get(trimmed) {
                        *src_str = local_path.to_string_lossy().to_string();
                    }
                }
            }
            BlockNode::Blockquote { content } | BlockNode::Callout { content, .. } => {
                apply_resolved_images(content, remote_map);
            }
            BlockNode::BulletList { items } | BlockNode::OrderedList { items, .. } => {
                for item in items {
                    apply_resolved_images(&mut item.content, remote_map);
                }
            }
            _ => {}
        }
    }
}

fn resolve_document_images_for_export(blocks: &mut [BlockNode]) {
    let mut unique_urls = std::collections::BTreeSet::new();
    collect_remote_image_urls(blocks, &mut unique_urls);
    let remote_map = fetch_remote_images_parallel(unique_urls.into_iter().collect());
    apply_resolved_images(blocks, &remote_map);
}

#[tauri::command]
async fn save_cached_image(base64: String, ext: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let payload = base64
            .split_once(";base64,")
            .map(|(_, p)| p)
            .unwrap_or(base64.as_str());
        let bytes = decode_base64(payload)
            .ok_or_else(|| "图片 Base64 解码失败".to_string())?;
        store_bytes_in_image_cache(&bytes, ext.as_deref().unwrap_or("png"))
    })
    .await
    .map_err(|e| format!("保存缓存图片任务异常: {e}"))?
}

#[tauri::command]
async fn read_cached_image(cache_uri: String) -> Result<CachedImagePayload, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = resolve_cache_uri_to_path(&cache_uri)
            .ok_or_else(|| format!("缓存图片不存在: {cache_uri}"))?;
        let bytes = std::fs::read(&path).map_err(|e| format!("读取缓存图片失败: {e}"))?;
        let mime = match path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase()
            .as_str()
        {
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => "image/png",
        };
        Ok(CachedImagePayload {
            mime: mime.to_string(),
            base64: encode_base64(&bytes),
        })
    })
    .await
    .map_err(|e| format!("读取缓存图片任务异常: {e}"))?
}

#[tauri::command]
async fn export_docx(
    mut document: Document,
    preset_id: String,
    output_path: Option<String>,
    base_dir: Option<String>,
) -> Result<ExportResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let theme = resolve_theme(&preset_id)?;
        let base_dir_buf = base_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);

        let default_name = match output_path {
            Some(ref raw) if !raw.trim().is_empty() => {
                let p = PathBuf::from(raw.trim());
                if p.is_absolute() {
                    resolve_document_images_for_export(&mut document.content);
                    return run_docx_compile(&document, &theme, p, base_dir_buf);
                }
                raw.trim().to_string()
            }
            _ => format!("LMDoc_{preset_id}.docx"),
        };

        let Some(mut docx_path) = pick_save_path_native("选择导出 Word 文档位置", &default_name)?
        else {
            return Ok(ExportResponse {
                cancelled: true,
                docx_path: None,
            });
        };

        if docx_path.extension().and_then(|e| e.to_str()) != Some("docx") {
            docx_path.set_extension("docx");
        }

        resolve_document_images_for_export(&mut document.content);
        run_docx_compile(&document, &theme, docx_path, base_dir_buf)
    })
    .await
    .map_err(|e| format!("导出任务异常中断: {e}"))?
}

fn run_docx_compile(
    document: &Document,
    theme: &ThemeSpec,
    docx_path: PathBuf,
    base_dir: Option<PathBuf>,
) -> Result<ExportResponse, String> {
    let opts = DocxOptions {
        reference_docx: None,
        base_dir,
    };
    compile_to_file(document, theme, &opts, &docx_path).map_err(|e| e.to_string())?;

    Ok(ExportResponse {
        cancelled: false,
        docx_path: Some(docx_path.display().to_string()),
    })
}

#[tauri::command]
async fn save_text_file(filename: String, content: String) -> Result<SaveTextResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let trimmed = filename.trim();
        if trimmed.is_empty() {
            return Err("文件名不能为空".to_string());
        }
        let path = PathBuf::from(trimmed);
        let target = if path.is_absolute() {
            path
        } else {
            match pick_save_path_native("选择保存文件位置", trimmed)? {
                Some(chosen) => chosen,
                None => {
                    return Ok(SaveTextResponse {
                        cancelled: true,
                        path: None,
                    });
                }
            }
        };
        atomic_write_string(&target, &content)?;
        Ok(SaveTextResponse {
            cancelled: false,
            path: Some(target.display().to_string()),
        })
    })
    .await
    .map_err(|e| format!("保存任务异常中断: {e}"))?
}

fn read_open_text_response(path: PathBuf) -> Result<OpenTextResponse, String> {
    let clean_path = lmdoc_pdf::strip_verbatim_prefix(&path);
    let meta = std::fs::metadata(&clean_path).map_err(|e| format!("读取文件信息失败: {e}"))?;
    if !meta.is_file() {
        return Err("目标不是有效文件".to_string());
    }
    if meta.len() > MAX_OPEN_TEXT_BYTES {
        return Err(format!(
            "文件过大（{:.1} MB），最大支持 50 MB 文本文件",
            meta.len() as f64 / (1024.0 * 1024.0)
        ));
    }
    let raw = std::fs::read_to_string(&clean_path).map_err(|e| format!("读取文件失败: {e}"))?;
    let content = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw).to_string();
    let filename = clean_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "未命名.md".to_string());
    let lower_name = filename.to_ascii_lowercase();
    let is_project_json = (lower_name.ends_with(".lmdoc.json")
        || lower_name.ends_with(".lmdoc")
        || lower_name.ends_with(".json"))
        && content.trim_start().starts_with('{');
    let document = if is_project_json {
        None
    } else {
        let is_html = lower_name.ends_with(".html") || lower_name.ends_with(".htm");
        let input = ClipboardInput::from_clipboard(
            content.clone(),
            if is_html { Some(content.clone()) } else { None },
        );
        Some(clean_clipboard(&input, &CleanOptions::default()).document)
    };
    Ok(OpenTextResponse {
        cancelled: false,
        path: Some(clean_path.display().to_string()),
        filename: Some(filename),
        content: Some(content),
        document,
    })
}

fn enqueue_preloaded_open_file(path: PathBuf) {
    let handle = std::thread::spawn(move || read_open_text_response(path));
    if let Ok(mut queue) = pending_open_files().lock() {
        queue.push(handle);
    }
}

fn resolve_cli_file_arg(raw: &std::ffi::OsStr) -> Option<PathBuf> {
    let s = raw.to_string_lossy();
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    if trimmed.starts_with("file://") {
        if let Ok(url) = tauri::Url::parse(trimmed) {
            if let Ok(p) = url.to_file_path() {
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        return None;
    }
    let candidate = PathBuf::from(raw);
    if candidate.is_file() {
        return Some(candidate);
    }
    None
}

fn collect_cli_open_files() {
    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .filter_map(|arg| resolve_cli_file_arg(&arg))
        .collect();
    for path in paths {
        enqueue_preloaded_open_file(path);
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn handle_opened_file_path(app: &tauri::AppHandle, path: PathBuf) {
    use tauri::Emitter;
    if !path.is_file() {
        return;
    }
    if !FRONTEND_READY.load(Ordering::SeqCst) {
        enqueue_preloaded_open_file(path);
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        if let Ok(resp) = read_open_text_response(path) {
            if let Some(win) = handle.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
            let _ = handle.emit("lmdoc://open-file", resp);
        }
    });
}

#[tauri::command]
async fn take_pending_open_file() -> Result<Option<OpenTextResponse>, String> {
    FRONTEND_READY.store(true, Ordering::SeqCst);
    let next_handle = pending_open_files()
        .lock()
        .ok()
        .and_then(|mut q| q.pop());
    let Some(handle) = next_handle else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .join()
            .map_err(|_| "预加载启动文件线程异常".to_string())?
            .map(Some)
    })
    .await
    .map_err(|e| format!("打开启动文件异常中断: {e}"))?
}

#[tauri::command]
async fn open_text_file(prompt: Option<String>) -> Result<OpenTextResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let prompt_str = prompt.as_deref().unwrap_or("选择要打开的文件");
        let Some(path) = pick_open_path_native(prompt_str)? else {
            return Ok(OpenTextResponse {
                cancelled: true,
                path: None,
                filename: None,
                content: None,
                document: None,
            });
        };
        read_open_text_response(path)
    })
    .await
    .map_err(|e| format!("打开文件任务异常中断: {e}"))?
}

fn main() {
    collect_cli_open_files();
    prune_image_cache_background();
    let app = tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                if let Some(win) = handle.get_webview_window("main") {
                    reveal_main_window(&win);
                }
            });
            // Pre-compile cleaner regex DFAs in the background when starting blank
            // so the first paste or .md import has zero regex cold-start latency.
            std::thread::spawn(|| {
                lmdoc_cleaner::warm_up();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            show_main_window,
            take_pending_open_file,
            clean_paste,
            purify_ast,
            print_document,
            save_cached_image,
            read_cached_image,
            list_themes,
            get_theme_bundle,
            save_theme,
            delete_or_reset_theme,
            export_docx,
            export_pdf,
            save_text_file,
            open_text_file,
        ])
        .build(tauri::generate_context!())
        .expect("error while building LMDoc Tauri application");

    app.run(|app_handle, event| {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let tauri::RunEvent::Opened { urls } = event {
            for url in urls {
                if let Ok(path) = url.to_file_path() {
                    handle_opened_file_path(app_handle, path);
                }
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = (app_handle, event);
    });
}
