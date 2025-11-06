pub mod cli;
pub mod db;
pub mod package;

use anyhow::Result;

pub fn run() -> Result<()> {
    cli::run()
}
