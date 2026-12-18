//! Thin CLI shell over the `tb-tmf` library: private TMF archives and research datasets.
use std::{
    fs,
    io::{self, BufRead, Write},
    path::Path,
};

type Result<T> = std::result::Result<T, tb_tmf::Error>;

fn main() -> Result<()> {
    let raw_args = std::env::args().skip(1).collect::<Vec<_>>();
    let overwrite = raw_args.iter().any(|arg| arg == "--overwrite");
    let args: Vec<String> = raw_args
        .iter()
        .filter(|arg| arg.as_str() != "--overwrite")
        .cloned()
        .collect();
    match args.as_slice() {
        [op, out] if op == "tournaments" => {
            tb_tmf::tournaments(Path::new(out), None, overwrite)
        }
        [op, out, archive] if op == "tournaments" => tb_tmf::tournaments(
            Path::new(out),
            Some(Path::new(archive)),
            overwrite,
        ),
        [op] if op == "features" || op == "fidelity" => tb_tmf::measure(op == "fidelity"),
        [op] if op == "audit" => tb_tmf::audit(),
        [op, labels, out] if op == "pilot" => tb_tmf::export(
            Path::new(labels),
            Path::new(out),
            overwrite,
        ),
        [op, input, out] if op == "pack" => {
            tb_tmf::pack(&fs::read(input)?, Path::new(out), overwrite).map(drop)
        }
        [op, input, out] if op == "restore" => {
            Ok(fs::File::create_new(out)?.write_all(&tb_tmf::restore(Path::new(input))?)?)
        }
        [op, out] if op == "replays" => {
            let mut staging = tb_tmf::Staging::new(Path::new(out), overwrite)?;
            let mut n = 0;
            for line in io::stdin().lock().lines() {
                let mut tables = tb_tmf::Tables::default();
                tb_tmf::replay(&fs::read(line?)?, &mut tables)?;
                staging.add(&tables)?;
                n += 1;
            }
            staging.finish()?;
            println!("{n} replays");
            Ok(())
        }
        [op, rest @ ..] if op == "inspect" => tb_tmf::inspect(rest),
        [op, rest @ ..] if op == "relabel" => tb_tmf::relabel(rest),
        _ => Err("tmf pack INPUT ARCHIVE | restore ARCHIVE OUTPUT | replays DIR < paths | pilot LABELS DIR < boards | tournaments DIR [ARCHIVE] < rounds | inspect FLAGS | relabel FLAGS | features | fidelity | audit".into()),
    }
}
