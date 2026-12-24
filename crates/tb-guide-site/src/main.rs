//! Command line entry point of the tech guide generator.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use tb_analysis::GuideReport;
use tb_guide_site::{BaseUrl, Site, SiteError};

/// Write the static tech guide.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {
    /// Public URL the output directory is served from, e.g. https://example.org
    #[arg(long)]
    base_url: BaseUrl,
    /// Output directory. Its `guide/` folder and `robots.txt` are replaced.
    #[arg(long)]
    out: PathBuf,
    /// Unit portraits named `<unit ID>.webp`
    #[arg(long, default_value = "apps/web/art/units")]
    art: PathBuf,
}

fn run(args: &Args) -> Result<(), SiteError> {
    let report = GuideReport::bundled();
    let site = Site::build(&report, &args.base_url, &args.art)?;
    site.write(&args.out)?;
    let techs = report.techs().count();
    let notes = report.techs().filter(|(_, tech)| tech.note.is_some());
    println!(
        "Wrote {} files for {} units of build {} to {}. {} of {techs} techs have a pick note.",
        site.files().len(),
        report.units.len(),
        report.catalog_build,
        args.out.display(),
        notes.count(),
    );
    Ok(())
}

fn main() -> ExitCode {
    match run(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
