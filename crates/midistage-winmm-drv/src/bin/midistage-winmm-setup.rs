use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use midistage_winmm::{
    install_driver, query_driver_status, set_configured_port_name, uninstall_driver,
    DEFAULT_DLL_FILENAME, DEFAULT_PORT_NAME,
};

fn print_usage() {
    eprintln!(
        "midistage-winmm-setup — register/manage the pure-Rust Windows user-mode WinMM virtual MIDI DLL\n\
         \n\
         Commands:\n\
           status                                  Show registration status, Drivers32 slot, and port name\n\
           rename <name>                           Update per-user virtual MIDI display name (no admin needed)\n\
           install [--dll <path>] [--name <name>]  Register midistage_winmm.dll in HKLM Drivers32 (admin)\n\
           uninstall                               Remove midistage_winmm.dll from HKLM Drivers32 (admin)"
    );
}

fn default_dll_path() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(DEFAULT_DLL_FILENAME)))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DLL_FILENAME))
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
                "supported_os={} registered={} slot={} port_name=\"{}\" dll={}",
                status.is_supported_os,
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
            let mut dll_path = default_dll_path();
            let mut port_name = DEFAULT_PORT_NAME.to_owned();
            let mut i = 1_usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--dll" => {
                        let Some(val) = args.get(i + 1) else {
                            eprintln!("error: --dll requires a path");
                            return ExitCode::from(2);
                        };
                        dll_path = PathBuf::from(val);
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
            match install_driver(&dll_path, &port_name) {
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
        "uninstall" => match uninstall_driver() {
            Ok(true) => {
                println!("Removed midistage_winmm from HKLM Drivers32");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                println!("midistage_winmm was not registered in HKLM Drivers32");
                ExitCode::SUCCESS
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
