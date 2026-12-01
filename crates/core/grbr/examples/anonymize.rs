//! Write an anonymized copy of a replay: `cargo run -p tb-grbr --example anonymize -- <in> <out>`

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: anonymize <in.grbr> <out.grbr>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(input).expect("readable replay");
    match tb_grbr::anonymize::anonymize(&bytes) {
        Ok(xml) => std::fs::write(output, xml).expect("writable output"),
        Err(e) => {
            eprintln!("{input}: {e}");
            std::process::exit(1);
        }
    }
}
