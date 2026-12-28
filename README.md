<div align="center">

# LMDoc

**面向大模型输出与学术 / 公文场景的 Word 级 Markdown 精排编辑器与原生 DOCX 编译器**

**简体中文** | [English](README.en.md)

</div>

---

LMDoc 是一款基于 **Rust + Tauri 2 + ProseMirror** 构建的跨平台桌面排版软件与命令行编译器。它专为解决「从大模型网页（ChatGPT、DeepSeek、Claude、Gemini、通义千问、豆包等）复制的内容或 PDF-OCR 转换得到的脏 Markdown，粘贴到 Word 后公式乱码、格式崩坏、三线表错位」的痛点而设计——**无需安装 Pandoc、LaTeX 或 Office 宏**，一键清洗、A4 实时精排并导出**原生可编辑 OMML 公式 Word (`.docx`)** 与**独立 PDF (`.pdf`)**。

## 核心特性

### 1. 脏 Markdown 与网页划选双轨清洗（`lmdoc-cleaner`）
- **HTML / Markdown 双轨解析**：直接复制网页划选内容时，自动从 KaTeX / MathJax DOM 节点无损提取 LaTeX 源码，避免网页复制导致公式丢失或重复渲染。
- **AI 噪声一键剥离**：可按需开关去除首尾 AI 客套话、`<think>` 深度思考块、联网检索引用角标（如 `[1]`、`【2】`）、Emoji 列表符号、标题硬编码序号，以及正文中被误包反引号的伪行内代码。
- **中文排版修复与题注吸纳**：自动修复中文标点邻接处 `**加粗**` 失效问题，智能将紧邻表格/图片前后的「图 1 / 表 1」段落吸纳为正式题注。

### 2. 极端公式兼容与原生 Word OMML 引擎（`lmdoc-omml`）
- **纯 Rust LaTeX → Word 原生 OMML**：导出的 `.docx` 中所有行内与块级公式均为 Microsoft Word 原生可编辑公式对象（OMML），非低清截图。
- **深度兼容 PDF-OCR 与老旧 / 冷僻语法**：
  - 完整支持老式字体开关（`\rm`, `\bf`, `\it`, `\cal`, `\tt`, `\sf`, `\sc`）及其花括号/下标作用域（如 `J_{\rm eff}`）；
  - 保守纠错 PDF-OCR 常见的命令粘连（如 `\mathbf{\deltaH}` → `\mathbf{\delta H}`、`\mathcalL` → `\mathcal{L}`）、双重上下标（`x_a_b`）、未闭合 `\left`/`\right` 与花括号、多余尾随反斜杠、Unicode 数学符号与全角运算符；
  - 内置 `physics`、`mhchem`（`\ce`/`\pu`）、`siunitx`（`\SI`/`\si`/`\unit`）、AMS / RevTeX / `mathtools` 等常用宏映射。
- **所见即所得公式精修**：精排视图双击任意公式即可弹出浮层编辑器，支持常用符号快捷插入与 KaTeX 实时预览。

### 3. Word A4 精排 + Markdown 源码双模编辑器
- **Word A4 所见即所得精排**：基于 ProseMirror 实现真实 A4 页边距与分页分隔线，提供类 Word 工具栏（标题层级、中英字体、字号、行距、文字颜色、高亮、对齐、首行缩进、多级列表、分页符）。
- **表格与图表专业控制**：
  - 表格自动适配 A4 版心宽度（无横向滚动条溢出），点击表格弹出浮动工具栏（增删行列、合并/拆分单元格、对齐、表头切换、编辑表注），支持学术三线表；
  - 本地图片支持拖拽/粘贴并写入本地缓存，网络图片支持 URL 直链；Mermaid 流程图与内联 SVG 实时渲染，支持宽度预设（30% / 50% / 75% / 100%）、拖拽调宽与对齐。
- **Markdown 源码模式**：支持直接打开并保存回原 `.md` 文件，精排视图的临时排版调整不会污染原始 Markdown 源码，也可一键「对齐 MD」重置。
- **双语界面与深浅外观**：默认简体中文界面，顶部菜单栏一键切换 **中文 / English** 与 **浅色 / 深色** 模式，并自动记住用户偏好。

### 4. 可定制主题排版系统（`lmdoc-theme`）
- 内置三套专业排版预设：
  - **学术论文**（宋体 + Times New Roman、小四/五号、1.5 倍行距、首行缩进 2 字符、多级数字自动编号、学术三线表）
  - **标准公文**（仿宋 + 黑体、公文层级序号 `一、` / `（一）`、标准公文页边距）
  - **技术报告**（现代无衬线标题、代码块浅灰底纹、清晰层级）
- 内置可视化**主题管理器**：可修改页边距、字体、字号、行距、缩进、编号样式、三线表与页眉页码，支持新建、复制、删除自定义主题或一键恢复内置默认。

### 5. 多格式高质量导出
- **原生 Word（`.docx`）**：支持并行抓取并内嵌远程图片、自动将 WebP 转码为 Word 兼容的 PNG、自动将 Mermaid / SVG 图形 2× 高清栅格化内嵌，支持自动表头跨页重复与防跨页断行。
- **独立 PDF（`.pdf`）**：macOS 内置原生 WebKit 离线 PDF 引擎，Windows 自动调用系统 Edge/Chrome 无头打印管线（含隔离用户目录与重试兜底），离线完整内嵌 KaTeX 字体。
- **其他格式**：导出清洗后标准 Markdown（`.md`）、自包含单文件网页（`.html`）以及可二次编辑的 LMDoc 项目文件（`.lmdoc.json`）。

---

## 系统架构

LMDoc 采用五层单一事实来源（Single Source of Truth）的 Rust Workspace 架构：

| 模块 | 路径 | 职责 |
| :--- | :--- | :--- |
| **语义 AST** | `crates/lmdoc-ast` | 强类型中间文档表示（标题、段落、行内格式、公式、表格、图注、Mermaid/SVG、分页符） |
| **脏文本清洗器** | `crates/lmdoc-cleaner` | HTML / Markdown 双轨清洗、KaTeX 提取、AI 噪声剥离、CJK 修复与结构化解析 |
| **主题引擎** | `crates/lmdoc-theme` | 排版规范定义（`ThemeSpec`）、持久化配置存储与 CSS 变量生成 |
| **公式编译器** | `crates/lmdoc-omml` | LaTeX 词法/语法解析、保守容错修复与 Word 原生 OMML XML 生成 |
| **Word 导出器** | `crates/lmdoc-docx` | OpenXML `.docx` 生成、并行图片抓取、WebP→PNG 转码、三线表与样式表构建 |
| **PDF 导出器** | `crates/lmdoc-pdf` | 跨平台独立 PDF 渲染（macOS 原生 WebKit helper / Windows Chromium 无头管线） |
| **命令行工具** | `crates/lmdoc-cli` | 批处理清洗与导出 CLI，适合脚本集成与 CI 自动化 |
| **桌面端宿主** | `apps/desktop/src-tauri` | Tauri 2 原生桥接、文件对话框、本地图片缓存与跨平台窗口集成 |
| **桌面端前端** | `apps/desktop/web` | TypeScript + Vite + ProseMirror + KaTeX + Mermaid 编辑器与双语 UI |

---

## 下载与安装

前往本仓库的 **[GitHub Releases](../../releases)** 页面下载最新构建产物：

- **Windows (x64)**：
  - `LMDoc-windows-amd64-portable.zip`（绿色便携版，解压即用）
  - `LMDoc_*_x64-setup.exe`（NSIS 标准安装包）
- **macOS (Apple Silicon / arm64)**：
  - `LMDoc-macos-arm64.zip`（解压后将 `LMDoc.app` 拖入「应用程序」文件夹即可；首次打开若提示未公证，可在系统设置「隐私与安全性」中点击「仍要打开」或执行 `xattr -dr com.apple.quarantine /Applications/LMDoc.app`）

---

## 命令行（CLI）用法

除了桌面编辑器，也可以直接使用 `lmdoc-cli` 在终端批量清洗与导出：

```bash
# 查看所有子命令与参数
cargo run -p lmdoc-cli -- --help

# 清洗脏 Markdown 并输出规范 Markdown / AST
cargo run -p lmdoc-cli -- clean input.md -o cleaned.md

# 直接将 Markdown 编译为原生 Word (.docx)，指定排版主题
cargo run -p lmdoc-cli -- export input.md -o output.docx --theme academic
```

---

## 本地开发与构建

### 环境要求
- **Rust**（stable，建议 1.80+）
- **Node.js**（20+）与 `npm`
- macOS 构建独立 `.app` 需 Xcode Command Line Tools（提供 `swiftc` 与 `codesign`）
- Windows 交叉编译（在 macOS 上编译 Windows x64）需安装 `cargo-xwin`

### 运行测试与代码检查

```bash
# 1. Rust 工作区单元测试与零警告 Clippy 门禁
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# 2. Tauri 桌面端 Clippy 检查
(cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings)

# 3. 前端 TypeScript 类型检查、单元测试与生产构建
(cd apps/desktop/web && npm ci && npx tsc --noEmit && npm test && npm run build)
```

### 本地打包

```bash
# macOS (Apple Silicon) 一键构建并签名 LMDoc.app（含原生 WebKit PDF helper）
bash scripts/build_macos_app.sh

# 在 macOS 上交叉编译 Windows x64 便携版可执行文件
(cd apps/desktop/src-tauri && cargo-xwin build --release --target x86_64-pc-windows-msvc)
```

### GitHub Actions 自动构建与发布

仓库配置了 `.github/workflows/release.yml`：
- 推送 `v*` 标签（如 `git tag v0.1.0 && git push origin v0.1.0`）或在 GitHub Actions 页面手动触发 `workflow_dispatch` 时，会自动在 `windows-latest` 与 `macos-latest` 上运行全量测试、Clippy 门禁并构建双平台产物；
- 构建完成后自动创建或更新对应的 **GitHub Release**，并将 Windows 便携版、Windows NSIS 安装包与 macOS `.app` 压缩包直接上传至 Release 附件。

---

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
