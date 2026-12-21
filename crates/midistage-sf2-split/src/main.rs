use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use midistage_sf2_split::{split_soundfont_file_with_options, SplitOptions};

fn print_usage() {
    eprintln!(
        "Usage: midistage-sf2-split <input.sf2|sf3> --out <output-dir> [options]"
    );
    eprintln!("  Splits a SoundFont 2/3 (.sf2/.sf3) into content-hashed per-instrument micro slices + dual-compatible manifest.json.");
    eprintln!("  Options:");
    eprintln!("    --out, -o <dir>              Output directory for slices + manifest.json");
    eprintln!("    --namespace, -n <ns>         ID namespace prefix (e.g. expub/gm-musescore)");
    eprintln!("    --preset, -p <bank>:<prog>   Only emit selected preset(s) (repeatable)");
    eprintln!("    --gm1                        Only emit standard GM1 (bank 0:0..127 + standard drums 128:0)");
    eprintln!("    --compress-sf3               Compress uncompressed SF2 samples into Ogg Vorbis SF3 slices");
    eprintln!("    --sf3-quality <f32>          Ogg Vorbis VBR quality in [-0.2, 1.0] (default 0.45)");
    eprintln!("    --split-octaves              Split each preset into low (0-47), mid (48-72), high (73-127) key-range slices");
    eprintln!("    --key-ranges <tag:lo-hi,...> Custom key-range vertical splits");
    eprintln!("    --plain-filenames            Omit 8-char content hash from slice filenames");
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

fn parse_key_ranges(raw: &str) -> Result<Vec<(String, u8, u8)>, String> {
    let mut out = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let Some((tag, span)) = item.split_once(':') else {
            return Err(format!("expected <tag>:<lo>-<hi>, got `{item}`"));
        };
        let Some((lo_s, hi_s)) = span.split_once('-') else {
            return Err(format!("expected <lo>-<hi>, got `{span}`"));
        };
        let lo: u8 = lo_s
            .parse()
            .map_err(|_| format!("invalid min MIDI note `{lo_s}`"))?;
        let hi: u8 = hi_s
            .parse()
            .map_err(|_| format!("invalid max MIDI note `{hi_s}`"))?;
        if lo > hi || hi > 127 {
            return Err(format!("invalid MIDI note range {lo}-{hi} (must satisfy 0<=lo<=hi<=127)"));
        }
        out.push((tag.trim().to_owned(), lo, hi));
    }
    Ok(out)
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
            "--gm1" => {
                for prog in 0_u8..=127_u8 {
                    filter.insert((0_u16, prog));
                }
                filter.insert((128_u16, 0_u8));
            }
            "--compress-sf3" => {
                options.compress_sf3 = true;
            }
            "--sf3-quality" => {
                idx += 1;
                let Some(val) = args.get(idx) else {
                    eprintln!("[ERROR] missing float value after --sf3-quality");
                    return ExitCode::from(2);
                };
                match val.parse::<f32>() {
                    Ok(q) if q.is_finite() && (-0.2..=1.0).contains(&q) => {
                        options.sf3_quality = q;
                    }
                    _ => {
                        eprintln!("[ERROR] invalid --sf3-quality `{val}` (expected -0.2..=1.0)");
                        return ExitCode::from(2);
                    }
                }
            }
            "--split-octaves" => {
                options.key_ranges = vec![
                    ("low".to_owned(), 0, 47),
                    ("mid".to_owned(), 48, 72),
                    ("high".to_owned(), 73, 127),
                ];
            }
            "--key-ranges" => {
                idx += 1;
                let Some(spec) = args.get(idx) else {
                    eprintln!("[ERROR] missing range list after --key-ranges");
                    return ExitCode::from(2);
                };
                match parse_key_ranges(spec) {
                    Ok(ranges) => options.key_ranges = ranges,
                    Err(msg) => {
                        eprintln!("[ERROR] {msg}");
                        return ExitCode::from(2);
                    }
                }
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
        eprintln!("[ERROR] missing <input.sf2|sf3>");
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
            let total_bytes: usize = manifest.entries.iter().map(|e| e.size_bytes).sum();
            println!(
                "[OK] Sliced {} entries ({:.2} MB) into {} (manifest.json written)",
                manifest.entries.len(),
                total_bytes as f64 / (1024.0 * 1024.0),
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
