// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("tlgp-auto-generate") {
        std::process::exit(figma_agy_studio_lib::tlgp_gdocs::run_auto_generate_cli(&args[2..]));
    }
    figma_agy_studio_lib::run()
}

