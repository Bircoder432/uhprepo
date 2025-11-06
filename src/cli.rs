use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::db;
use crate::package::RepositoryConfig;

#[derive(Parser)]
#[command(name = "uhprepo")]
#[command(about = "UHP Repository Database Generator")]
#[command(version)]
pub struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Generate packages and sources databases
    Generate {
        /// Path to repository root
        #[arg(default_value = ".")]
        path: String,

        /// Repository base URL
        #[arg(short, long)]
        url: String,

        /// Force regeneration even if no changes detected
        #[arg(short, long)]
        force: bool,
    },

    /// Initialize repository structure
    Init {
        /// Repository name
        #[arg(short, long)]
        name: String,

        /// Repository architecture
        #[arg(short, long)]
        arch: String,

        /// Repository description
        #[arg(short, long, default_value = "UHP Repository")]
        description: String,

        /// Path where to create repository
        #[arg(default_value = ".")]
        path: String,
    },

    /// Query packages from database
    Query {
        /// Path to repository
        #[arg(default_value = ".")]
        path: String,

        /// Architecture
        #[arg(short, long)]
        arch: String,

        /// Package name to search for (optional)
        package_name: Option<String>,

        /// Query sources instead of packages
        #[arg(short, long)]
        sources: bool,

        /// Show detailed information
        #[arg(short, long)]
        verbose: bool,
    },

    /// List all available architectures
    ListArch {
        /// Path to repository
        #[arg(default_value = ".")]
        path: String,
    },

    /// Show repository information
    Info {
        /// Path to repository
        #[arg(default_value = ".")]
        path: String,

        /// Architecture
        #[arg(short, long)]
        arch: String,
    },

    /// Clean database (remove all entries)
    Clean {
        /// Path to repository
        #[arg(default_value = ".")]
        path: String,

        /// Architecture
        #[arg(short, long)]
        arch: String,

        /// Also remove package files
        #[arg(short, long)]
        files: bool,
    },
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();

    let runtime = tokio::runtime::Runtime::new()?;

    match cli.command {
        Commands::Init {
            name,
            arch,
            description,
            path,
        } => {
            runtime.block_on(async {
                let config = RepositoryConfig {
                    name,
                    arch,
                    description,
                };

                db::init_repository(&path, config).await
            })?;
            println!("✓ Repository initialized at: {}", path);
        }

        Commands::Generate { path, url, force } => {
            runtime.block_on(async {
                println!("Generating databases for repository: {}", path);
                println!("Base URL: {}", url);
                if force {
                    println!("Force regeneration enabled");
                }
                db::generate_databases(&path, &url, force).await
            })?;
            println!("✓ Database generation completed!");
        }

        Commands::Query {
            path,
            arch,
            package_name,
            sources,
            verbose,
        } => {
            runtime.block_on(async {
                let db_path = std::path::Path::new(&path)
                    .join("repo")
                    .join(&arch)
                    .join("repository.db");

                if !db_path.exists() {
                    anyhow::bail!("Database not found for architecture: {}", arch);
                }

                if sources {
                    let results = db::query_sources(&db_path, package_name.as_deref()).await?;
                    if verbose {
                        println!("Sources found: {}", results.len());
                        println!("{:<20} {:<15} {}", "Package", "Version", "URL");
                        println!("{}", "-".repeat(60));
                    } else {
                        println!("Sources: {}", results.len());
                    }

                    for source in results {
                        if verbose {
                            println!(
                                "{:<20} {:<15} {}",
                                source.packagename, source.pkgver, source.url
                            );
                        } else {
                            println!("{} {}", source.packagename, source.pkgver);
                        }
                    }
                } else {
                    let results = db::query_packages(&db_path, package_name.as_deref()).await?;
                    if verbose {
                        println!("Packages found: {}", results.len());
                        println!("{:<20} {:<15} {}", "Package", "Version", "URL");
                        println!("{}", "-".repeat(60));
                    } else {
                        println!("Packages: {}", results.len());
                    }

                    for package in results {
                        if verbose {
                            println!(
                                "{:<20} {:<15} {}",
                                package.packagename, package.pkgver, package.url
                            );
                        } else {
                            println!("{} {}", package.packagename, package.pkgver);
                        }
                    }
                }
                Ok::<(), anyhow::Error>(())
            })?;
        }

        Commands::ListArch { path } => {
            runtime.block_on(async {
                let architectures = db::list_architectures(&path).await?;
                println!("Available architectures:");
                for arch in architectures {
                    println!("  - {}", arch);
                }
                Ok::<(), anyhow::Error>(())
            })?;
        }

        Commands::Info { path, arch } => {
            runtime.block_on(async {
                let info = db::get_repository_info(&path, &arch).await?;
                println!("Repository Information:");
                println!("  Name: {}", info.name);
                println!("  Architecture: {}", info.arch);
                println!("  Description: {}", info.description);
                println!("  Packages: {}", info.package_count);
                println!("  Sources: {}", info.source_count);
                Ok::<(), anyhow::Error>(())
            })?;
        }

        Commands::Clean { path, arch, files } => {
            runtime.block_on(async {
                println!("Cleaning database for architecture: {}", arch);
                if files {
                    println!("Also removing package files");
                }
                db::clean_database(&path, &arch, files).await?;
                println!("✓ Clean completed");
                Ok::<(), anyhow::Error>(())
            })?;
        }
    }

    Ok(())
}
