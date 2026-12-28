use rfdriver::{mock_ts_packet, serve, ServerState};
use std::path::PathBuf;

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn arg_dir(args: &[String]) -> PathBuf {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--dir" {
            if let Some(v) = args.get(i + 1) {
                return PathBuf::from(v);
            }
        }
        i += 1;
    }
    exe_dir()
}

fn print_usage() {
    println!("RFDriver (foundation, mock tuner only; no real device yet)");
    println!("Usage:");
    println!("  rfdriver serve [--dir <folder>]   start control + TS servers");
    println!("  rfdriver selftest                 run built-in checks");
    println!("  rfdriver token [--dir <folder>]   show/create the auth token file");
    println!("  rfdriver plugin-check <file>      validate a plugin descriptor");
}

fn selftest() -> i32 {
    let mut ok = true;
    let mut check = |name: &str, passed: bool| {
        println!("{} {}", if passed { "OK " } else { "FAIL" }, name);
        ok &= passed;
    };
    check("mock TS packet", mock_ts_packet(0)[0] == 0x47);
    check(
        "plugin ABI version",
        rfdriver_plugin_api::check_abi_version(rfdriver_plugin_api::RF_PLUGIN_ABI_VERSION).is_ok()
            && rfdriver_plugin_api::check_abi_version(999).is_err(),
    );
    let dir = std::env::temp_dir().join(format!("rfdriver-selftest-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    // Port 0 = OS-assigned, avoids clashing with a running instance.
    let _ = std::fs::write(dir.join("rfdriver.ini"), "[RFDriver]\nControlPort=0\nTsPort=0\nLogToFile=0\n");
    match ServerState::new(dir.clone()) {
        Ok(state) => {
            check("config + token", state.token.len() == 64);
            match serve(state) {
                Ok((control, ts)) => check("servers bind", control != 0 && ts != 0 && control != ts),
                Err(e) => {
                    println!("FAIL servers bind: {e}");
                    ok = false;
                }
            }
        }
        Err(e) => {
            println!("FAIL config + token: {e}");
            ok = false;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("{}", if ok { "ALL OK" } else { "SOME FAILED" });
    if ok { 0 } else { 1 }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(|s| s.as_str()).unwrap_or("serve");
    let code = match command {
        "serve" => {
            let dir = arg_dir(&args);
            match ServerState::new(dir.clone()).and_then(|state| {
                let token = state.token.clone();
                serve(state).map(|ports| (ports, token))
            }) {
                Ok(((control, ts), _token)) => {
                    println!("RFDriver foundation (mock tuner only, no real device)");
                    println!("control port: {control}  TS port: {ts}");
                    println!("config/token/log folder: {}", dir.display());
                    println!("auth token is in rfdriver-token.txt in that folder");
                    println!("Press Ctrl+C to stop.");
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(3600));
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "selftest" => selftest(),
        "token" => {
            let dir = arg_dir(&args);
            let paths = rfdriver_core::config::ConfigPaths::in_dir(&dir);
            match rfdriver_core::token::load_or_create_token(&paths.token) {
                Ok(token) => {
                    println!("{token}");
                    println!("(saved in {})", paths.token.display());
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "plugin-check" => match args.get(1) {
            Some(path) => match rfdriver_plugin_api::load_plugin(std::path::Path::new(path)) {
                Ok(plugin) => {
                    println!("OK plugin: {}", plugin.info.name);
                    println!("capability: {:?}", plugin.info.capability);
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            },
            None => {
                print_usage();
                2
            }
        },
        "help" | "--help" | "-h" => {
            print_usage();
            0
        }
        other => {
            eprintln!("unknown command: {other}");
            print_usage();
            2
        }
    };
    std::process::exit(code);
}
