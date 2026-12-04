//! Manual runner: `cargo run -p vdi-packager --example pack -- <repo> [scope] [includePng 0|1] [customRange]`
//! Prints the packager result JSON (same shape as the legacy `packVdiScripts`).

use std::path::PathBuf;
use vdi_packager::{pack_vdi_scripts, VdiOptions};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(repo) = args.first() else {
        eprintln!("usage: pack <repo> [scope] [includePng 0|1] [customRange]");
        std::process::exit(2);
    };
    let opts = VdiOptions {
        scope: args.get(1).cloned().unwrap_or_else(|| "branch".into()),
        include_png: args.get(2).map(|s| s == "1").unwrap_or(false),
        custom_range: args.get(3).cloned().unwrap_or_default(),
        ..Default::default()
    };
    match pack_vdi_scripts(&PathBuf::from(repo), &opts) {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
    }
}
