<div align="center">

# LMDoc

**Word-Grade Markdown Editor & Native DOCX Compiler for LLM Outputs, Academic Papers, and Formal Documents**

[简体中文](README.md) | **English**

</div>

---

LMDoc is a cross-platform desktop typesetting editor and CLI compiler built with **Rust + Tauri 2 + ProseMirror**. It solves a common pain point: pasting responses from LLM web apps (ChatGPT, DeepSeek, Claude, Gemini, Qwen, etc.) or PDF-to-Markdown OCR files into Word often breaks equations, tables, and formatting. With **zero Pandoc, LaTeX, or Office macro dependencies**, LMDoc cleans noisy Markdown/HTML, provides real-time A4 WYSIWYG layout editing, and exports **native editable OMML Word (`.docx`)** and **standalone PDF (`.pdf`)** files.

## Key Features

### 1. Dual-Track Dirty Markdown & Web-Selection Cleaner (`lmdoc-cleaner`)
- **HTML + Markdown Dual-Track Ingestion**: When pasting directly from browser selections, LMDoc extracts clean LaTeX source straight from KaTeX / MathJax DOM nodes without duplicated text or broken math.
- **Configurable AI Noise Stripping**: Toggleable rules to strip conversational AI pleasantries, `<think>` reasoning blocks, web search citation footnotes (`[1]`, `【2】`), emoji bullets, hardcoded heading numbers, and spurious inline code backticks in body prose.
- **CJK Typography & Caption Absorption**: Automatically repairs broken CJK `**bold**` boundaries adjacent to punctuation and absorbs figure/table caption paragraphs into structured table/figure captions.

### 2. Resilient Formula Engine & Native Word OMML Compiler (`lmdoc-omml`)
- **Pure-Rust LaTeX → Native Word OMML**: Every inline and display equation exported to `.docx` is a genuine, editable Microsoft Word OMML object—never a rasterized screenshot.
- **Hardened for PDF-OCR & Legacy/Rare Syntax**:
  - Full support for legacy TeX font switches (`\rm`, `\bf`, `\it`, `\cal`, `\tt`, `\sf`, `\sc`) including subscript/brace scoping (e.g. `J_{\rm eff}`);
  - Conservative auto-repair for common PDF-OCR glitches such as glued commands (`\mathbf{\deltaH}` → `\mathbf{\delta H}`, `\mathcalL` → `\mathcal{L}`), double subscripts/superscripts (`x_a_b`), unmatched `\left`/`\right` delimiters or braces, stray trailing backslashes, Unicode math symbols, and full-width operators;
  - Built-in macro coverage for `physics`, `mhchem` (`\ce`/`\pu`), `siunitx` (`\SI`/`\si`/`\unit`), AMS, RevTeX, and `mathtools`.
- **Interactive Math Popover**: Double-click any formula in WYSIWYG mode to edit LaTeX with quick snippets and live KaTeX preview.

### 3. Dual-Mode Editor: Word A4 WYSIWYG + Markdown Source
- **Word A4 WYSIWYG Layout**: Real A4 page margins and visual page-break pagination built on ProseMirror, paired with a Word-style ribbon (heading levels, CJK/Latin fonts, sizes, line spacing, text color, highlight, alignment, first-line indent, nested lists, and manual page breaks).
- **Tables, Images & Diagrams**:
  - Responsive tables that fit cleanly inside A4 margins without horizontal overflow, with a floating table toolbar (add/delete rows & columns, merge/split cells, alignment, header row toggle, captions) and academic three-line table styling;
  - Drag-and-drop or clipboard local images (stored in local cache), remote image URLs, and live-rendered Mermaid diagrams / inline SVGs with width presets (30% / 50% / 75% / 100%), drag-resize handles, and alignment controls.
- **Markdown Source Mode**: Open and save directly back to `.md` files without WYSIWYG layout tweaks overwriting your source, plus a one-click **Sync MD** reset.
- **Bilingual UI & Light/Dark Appearance**: Defaults to Simplified Chinese (`zh-CN`) with a one-click **中文 / EN** switcher and **Light / Dark** toggle in the top menubar (persisted locally).

### 4. Customizable Theme Engine (`lmdoc-theme`)
- Ships with three built-in presets: **Academic Paper**, **Official Document**, and **Technical Report** (supporting three-line tables, decimal/Chinese section auto-numbering, first-line indentation, headers, and page numbers).
- Built-in visual **Theme Manager**: customize margins, fonts, sizes, line height, indentation, heading numbering, table styles, and headers/footers; create, duplicate, delete custom themes, or reset built-ins to factory defaults.

### 5. High-Fidelity Multi-Format Export
- **Native Word (`.docx`)**: Parallel remote image fetching, automatic WebP → PNG transcoding for full Word compatibility, 2× high-DPI Mermaid/SVG rasterization, native OMML equations, repeating table headers, and row-split protection.
- **Standalone PDF (`.pdf`)**: Native WebKit offline PDF helper on macOS and headless Edge/Chrome print pipeline (with isolated profile and retry fallback) on Windows, with KaTeX fonts inlined offline.
- **Additional Exports**: Cleaned Markdown (`.md`), self-contained single-file HTML (`.html`), and editable LMDoc project files (`.lmdoc.json`).

---

## Architecture

LMDoc uses a five-layer Single-Source-of-Truth Rust Workspace architecture:

| Crate / App | Path | Responsibility |
| :--- | :--- | :--- |
| **Semantic AST** | `crates/lmdoc-ast` | Strongly typed intermediate document model (headings, paragraphs, marks, math, tables, figures, Mermaid/SVG, page breaks) |
| **Cleaner** | `crates/lmdoc-cleaner` | HTML/Markdown dual-track ingestion, KaTeX extraction, AI noise stripping, CJK repair, and AST parsing |
| **Theme Engine** | `crates/lmdoc-theme` | `ThemeSpec` definitions, persistent custom theme storage, and CSS custom property generation |
| **OMML Compiler** | `crates/lmdoc-omml` | LaTeX lexer/parser, conservative sanitizer, and native Microsoft Word OMML XML generator |
| **DOCX Exporter** | `crates/lmdoc-docx` | OpenXML `.docx` writer, parallel remote image fetcher, WebP→PNG transcoder, and three-line table builder |
| **PDF Exporter** | `crates/lmdoc-pdf` | Cross-platform standalone PDF rendering (macOS native WebKit helper / Windows headless Chromium pipeline) |
| **CLI** | `crates/lmdoc-cli` | Batch cleaning and export command-line tool for scripting and CI |
| **Desktop Host** | `apps/desktop/src-tauri` | Tauri 2 native commands, file dialogs, local image cache, and OS window integration |
| **Desktop Frontend** | `apps/desktop/web` | TypeScript + Vite + ProseMirror + KaTeX + Mermaid editor and bilingual UI |

---

## Download & Installation

Download prebuilt binaries from **[GitHub Releases](../../releases)**:

- **Windows (x64)**:
  - `LMDoc-windows-amd64-portable.zip` (portable archive, extract and run `LMDoc.exe`)
  - `LMDoc_*_x64-setup.exe` (standard NSIS installer)
- **macOS (Apple Silicon / arm64)**:
  - `LMDoc-macos-arm64.zip` (extract and move `LMDoc.app` to `/Applications`; if Gatekeeper warns about an ad-hoc signed build, allow it in **System Settings → Privacy & Security** or run `xattr -dr com.apple.quarantine /Applications/LMDoc.app`)

---

## CLI Usage

```bash
# Inspect available commands and flags
cargo run -p lmdoc-cli -- --help

# Clean dirty Markdown into normalized Markdown
cargo run -p lmdoc-cli -- clean input.md -o cleaned.md

# Export Markdown directly to native Word (.docx) with a chosen theme
cargo run -p lmdoc-cli -- export input.md -o output.docx --theme academic
```

---

## Local Development & Building

### Prerequisites
- **Rust** (stable, 1.80+ recommended)
- **Node.js** (20+) & `npm`
- On macOS: Xcode Command Line Tools (`swiftc` and `codesign`) for building standalone `LMDoc.app`
- Optional (for macOS → Windows x64 cross-compilation): `cargo-xwin`

### Run Tests & Lint Gates

```bash
# 1. Rust workspace tests and zero-warning Clippy
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 2. Tauri desktop Clippy gate
(cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings)

# 3. Frontend type-check, unit tests, and production bundle
(cd apps/desktop/web && npm ci && npx tsc --noEmit && npm test && npm run build)
```

### Local Packaging

```bash
# Build & ad-hoc sign standalone macOS LMDoc.app (including native WebKit PDF helper)
bash scripts/build_macos_app.sh

# Cross-compile Windows x64 portable binary from macOS
(cd apps/desktop/src-tauri && cargo-xwin build --release --target x86_64-pc-windows-msvc)
```

### GitHub Actions CI & Automated Releases

`.github/workflows/release.yml` automatically builds and publishes release assets:
- Triggered on pushing any `v*` tag (e.g., `git tag v0.1.0 && git push origin v0.1.0`) or manually via `workflow_dispatch`;
- Runs full Rust/TypeScript tests and zero-warning Clippy checks, builds both **Windows x64** (portable `.zip` + NSIS `.exe` installer) and **macOS arm64** (`LMDoc-macos-arm64.zip`), and publishes all compiled artifacts directly to **GitHub Releases**.

---

## License

Licensed under the [MIT License](LICENSE).
