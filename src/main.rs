use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;

use monofiles::adapters::config::TomlConfigStore;
use monofiles::adapters::fs::LocalFsAdapter;
use monofiles::adapters::tui;
use monofiles::usecase::manager::FileManagerService;

#[derive(Debug, Parser)]
#[command(
    name = "monofiles",
    version,
    about = "Fast, async terminal file manager inspired by Yazi"
)]
struct Cli {
    #[arg(
        value_name = "PATH",
        help = "Directory to open (defaults to current working directory)"
    )]
    path: Option<PathBuf>,

    #[arg(
        long = "cwd-file",
        value_name = "FILE",
        help = "Write the last visited directory to this file on exit (for shell cd integration)"
    )]
    cwd_file: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let (start_dir, initial_select) = match cli.path {
        Some(p) => {
            let resolved = if p.is_absolute() {
                p
            } else {
                std::env::current_dir()?.join(p)
            };
            if resolved.is_file() {
                let select = resolved
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string());
                let parent = resolved
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                (parent, select)
            } else {
                (resolved, None)
            }
        }
        None => (
            std::env::current_dir().context("failed to read current directory")?,
            None,
        ),
    };

    let start_dir = fs::canonicalize(&start_dir).unwrap_or(start_dir);
    let fs_adapter = Arc::new(LocalFsAdapter::new());
    let service = FileManagerService::new(fs_adapter);
    let config_store = Arc::new(TomlConfigStore::default());

    let final_cwd = tui::run(start_dir, initial_select, service, config_store).await?;

    if let Some(cwd_file) = cli.cwd_file {
        fs::write(&cwd_file, final_cwd.display().to_string())
            .with_context(|| format!("failed to write cwd file {}", cwd_file.display()))?;
    }

    Ok(())
}
