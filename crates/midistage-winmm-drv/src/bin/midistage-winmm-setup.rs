use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use midistage_winmm::{
    install_driver, install_embedded_driver, query_driver_status, set_configured_port_name,
    uninstall_embedded_driver, DEFAULT_PORT_NAME,
};

fn print_usage() {
    eprintln!(
        "midistage-winmm-setup — register/manage the pure-Rust Windows user-mode WinMM virtual MIDI DLL\n\
         \n\
         Commands:\n\
           status                                  Show registration status, Drivers32 slot, and port name\n\
           rename <name>                           Update per-user virtual MIDI display name (no admin needed)\n\
           install [--dll <path>] [--name <name>]  Install embedded DLL (or explicit --dll) in HKLM Drivers32\n\
           uninstall                               Remove midistage_winmm.dll from HKLM Drivers32"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return ExitCode::from(2);
    };

    match cmd {
        "status" => {
            let status = query_driver_status();
            println!(
                "supported_os={} embedded_dll={} registered={} slot={} port_name=\"{}\" dll={}",
                status.is_supported_os,
                status.has_embedded_dll,
                status.is_registered,
                status.registry_slot.as_deref().unwrap_or("-"),
                status.port_name,
                status.dll_path.as_deref().unwrap_or("-")
            );
            ExitCode::SUCCESS
        }
        "rename" => {
            let Some(name) = args.get(1) else {
                eprintln!("error: rename requires <name>");
                return ExitCode::from(2);
            };
            match set_configured_port_name(name) {
                Ok(clean) => {
                    println!("Updated Windows virtual MIDI display name to \"{clean}\"");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "install" => {
            let mut explicit_dll: Option<PathBuf> = None;
            let mut port_name = DEFAULT_PORT_NAME.to_owned();
            let mut i = 1_usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--dll" => {
                        let Some(val) = args.get(i + 1) else {
                            eprintln!("error: --dll requires a path");
                            return ExitCode::from(2);
                        };
                        explicit_dll = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--name" => {
                        let Some(val) = args.get(i + 1) else {
                            eprintln!("error: --name requires a display name");
                            return ExitCode::from(2);
                        };
                        port_name = val.clone();
                        i += 2;
                    }
                    other => {
                        eprintln!("error: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                }
            }
            let install_res = match explicit_dll {
                Some(path) => install_driver(&path, &port_name),
                None => install_embedded_driver(Some(&port_name)),
            };
            match install_res {
                Ok(status) => {
                    println!(
                        "Installed midistage_winmm in Drivers32 slot {} with display name \"{}\" ({})",
                        status.registry_slot.as_deref().unwrap_or("-"),
                        status.port_name,
                        status.dll_path.as_deref().unwrap_or("-")
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "uninstall" => match uninstall_embedded_driver() {
            Ok(status) if !status.is_registered => {
                println!("Removed midistage_winmm from HKLM Drivers32");
                ExitCode::SUCCESS
            }
            Ok(_) => {
                eprintln!("error: midistage_winmm is still registered");
                ExitCode::FAILURE
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            print_usage();
            ExitCode::from(2)
        }
    }
}
