use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use midistage_sf2_split::{split_soundfont_file_with_options, SplitOptions};

fn print_usage() {
    eprintln!(
        "Usage: midistage-sf2-split <input.sf2> --out <output-dir> [--namespace <ns>] [--preset <bank>:<program>]... [--plain-filenames]"
    );
    eprintln!("  Splits a SoundFont 2 (.sf2) into content-hashed per-instrument .sf2 slices + dual-compatible manifest.json.");
    eprintln!("  Example: midistage-sf2-split gm.sf2 --out ./expub-soundfont/gm-lite --namespace expub/gm-lite");
}

fn parse_preset_arg(raw: &str) -> Result<(u16, u8), String> {
    let Some((bank_str, prog_str)) = raw.split_once(':') else {
        return Err(format!("expected <bank>:<program>, got `{raw}`"));
    };
    let bank: u16 = bank_str
        .parse()
        .map_err(|_| format!("invalid bank number: `{bank_str}`"))?;
    let program: u8 = prog_str
        .parse()
        .map_err(|_| format!("invalid program number: `{prog_str}`"))?;
    if program > 127 {
        return Err(format!("program must be 0..=127, got {program}"));
    }
    Ok((bank, program))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let mut input_path: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut filter = BTreeSet::new();
    let mut options = SplitOptions::default();

    let mut idx = 0_usize;
    while idx < args.len() {
        match args[idx].as_str() {
            "--plain-filenames" => {
                options.should_hash_filenames = false;
            }
            "--namespace" | "-n" => {
                idx += 1;
                let Some(ns) = args.get(idx) else {
                    eprintln!("[ERROR] missing namespace after --namespace");
                    return ExitCode::from(2);
                };
                options.namespace = Some(ns.clone());
            }
            "--out" | "-o" => {
                idx += 1;
                let Some(dir) = args.get(idx) else {
                    eprintln!("[ERROR] missing directory after --out");
                    return ExitCode::from(2);
                };
                out_dir = Some(PathBuf::from(dir));
            }
            "--preset" | "-p" => {
                idx += 1;
                let Some(spec) = args.get(idx) else {
                    eprintln!("[ERROR] missing <bank>:<program> after --preset");
                    return ExitCode::from(2);
                };
                match parse_preset_arg(spec) {
                    Ok(pair) => {
                        filter.insert(pair);
                    }
                    Err(msg) => {
                        eprintln!("[ERROR] {msg}");
                        return ExitCode::from(2);
                    }
                }
            }
            other if !other.starts_with('-') && input_path.is_none() => {
                input_path = Some(PathBuf::from(other));
            }
            other => {
                eprintln!("[ERROR] unexpected argument: {other}");
                print_usage();
                return ExitCode::from(2);
            }
        }
        idx += 1;
    }

    let Some(in_path) = input_path else {
        eprintln!("[ERROR] missing <input.sf2>");
        print_usage();
        return ExitCode::from(2);
    };
    let Some(target_dir) = out_dir else {
        eprintln!("[ERROR] missing --out <output-dir>");
        print_usage();
        return ExitCode::from(2);
    };

    let filter_ref = if filter.is_empty() {
        None
    } else {
        Some(&filter)
    };

    match split_soundfont_file_with_options(&in_path, &target_dir, filter_ref, options) {
        Ok(manifest) => {
            println!(
                "[OK] Sliced {} presets into {} (manifest.json written)",
                manifest.entries.len(),
                target_dir.display()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("[ERROR] {err}");
            ExitCode::from(1)
        }
    }
}
