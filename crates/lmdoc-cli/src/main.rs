use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use lmdoc_cleaner::{CleanOptions, clean_markdown};
use lmdoc_docx::{DocxOptions, compile_to_file};
use lmdoc_pdf::{convert_docx_to_pdf, detect_available_backends};
use lmdoc_theme::{builtin_presets, load_preset};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "lmdoc",
    version,
    about = "LMDoc: Dirty-LLM-Markdown to Native DOCX/PDF Compiler (Rust Core)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Clean dirty LLM Markdown and compile directly to native .docx (and optionally .pdf)
    Convert {
        /// Input Markdown file path
        input: PathBuf,
        /// Output .docx file path
        #[arg(short, long)]
        output: PathBuf,
        /// Built-in ThemeSpec preset: academic | official | tech_report
        #[arg(short, long, default_value = "academic")]
        theme: String,
        /// Optional custom reference.docx template skeleton
        #[arg(long)]
        reference_docx: Option<PathBuf>,
        /// Also export a pixel-matched PDF via local Office/LibreOffice
        #[arg(long)]
        pdf: bool,
        /// Keep hardcoded heading numbers instead of stripping them
        #[arg(long)]
        keep_heading_numbers: bool,
        /// Treat input as a pre-built Semantic AST JSON file instead of Markdown
        #[arg(long)]
        from_ast: bool,
    },
    /// Run the 5-stage cleaner and print normalized Markdown or ProseMirror-compatible AST JSON
    Clean {
        /// Input Markdown file path
        input: PathBuf,
        /// Output Semantic AST as pretty JSON instead of normalized Markdown
        #[arg(long)]
        dump_ast: bool,
    },
    /// Inspect built-in ThemeSpec presets or export frontend CSS variables
    Themes {
        #[command(subcommand)]
        action: ThemeAction,
    },
    /// Check local environment for PDF export engines (LibreOffice, Microsoft Word, Typst)
    Doctor,
}

#[derive(Subcommand)]
enum ThemeAction {
    /// List all built-in ThemeSpec presets
    List,
    /// Export CSS custom properties for a given ThemeSpec preset
    ExportCss {
        /// Preset id: academic | official | tech_report
        preset: String,
    },
    /// Export full ThemeSpec JSON for a given preset
    ExportJson {
        /// Preset id: academic | official | tech_report
        preset: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Convert {
            input,
            output,
            theme,
            reference_docx,
            pdf,
            keep_heading_numbers,
            from_ast,
        } => {
            let raw = std::fs::read_to_string(&input)
                .with_context(|| format!("failed to read input file {}", input.display()))?;
            let theme_spec = load_preset(&theme)?;
            let docx_opts = DocxOptions {
                reference_docx,
                base_dir: input.parent().map(|p| p.to_path_buf()),
            };

            if from_ast {
                let doc: lmdoc_ast::Document = serde_json::from_str(&raw)
                    .with_context(|| format!("failed to parse AST JSON {}", input.display()))?;
                compile_to_file(&doc, &theme_spec, &docx_opts, &output)?;
                println!(
                    "Compiled AST {} -> {} (theme: {}, blocks: {})",
                    input.display(),
                    output.display(),
                    theme_spec.id,
                    doc.content.len(),
                );
            } else {
                let mut clean_opts = CleanOptions::default();
                if keep_heading_numbers {
                    clean_opts.strip_heading_numbers = false;
                }

                let cleaned = clean_markdown(&raw, &clean_opts);
                compile_to_file(&cleaned.document, &theme_spec, &docx_opts, &output)?;

                println!(
                    "Compiled {} -> {} (theme: {}, blocks: {}, citations stripped: {}, math normalized: {})",
                    input.display(),
                    output.display(),
                    theme_spec.id,
                    cleaned.document.content.len(),
                    cleaned.stats.stripped_citations,
                    cleaned.stats.normalized_math_delimiters,
                );
            }

            if pdf {
                let pdf_path = output.with_extension("pdf");
                let backend = convert_docx_to_pdf(&output, &pdf_path)?;
                println!(
                    "Exported PDF -> {} (via {})",
                    pdf_path.display(),
                    backend.display_name()
                );
            }
        }
        Commands::Clean { input, dump_ast } => {
            let raw = std::fs::read_to_string(&input)
                .with_context(|| format!("failed to read input file {}", input.display()))?;
            let cleaned = clean_markdown(&raw, &CleanOptions::default());
            if dump_ast {
                println!("{}", cleaned.document.to_json_pretty()?);
            } else {
                println!("{}", cleaned.normalized_markdown);
            }
        }
        Commands::Themes { action } => match action {
            ThemeAction::List => {
                for t in builtin_presets() {
                    println!("{:<12} | {} — {}", t.id, t.name, t.description);
                }
            }
            ThemeAction::ExportCss { preset } => {
                let t = load_preset(&preset)?;
                println!("{}", t.to_css());
            }
            ThemeAction::ExportJson { preset } => {
                let t = load_preset(&preset)?;
                println!("{}", t.to_json_pretty()?);
            }
        },
        Commands::Doctor => {
            let backends = detect_available_backends();
            if backends.is_empty() {
                println!("No local PDF engine detected (LibreOffice / Microsoft Word / Typst).");
                println!("DOCX compilation is 100% self-contained in Rust and works offline.");
            } else {
                println!("Detected PDF export backends:");
                for b in backends {
                    println!("  - {}", b.display_name());
                }
            }
        }
    }

    Ok(())
}
