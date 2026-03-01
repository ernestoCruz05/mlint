mod ipc;
mod renderer;
mod wayland;

use std::collections::HashSet;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, process};

use wayland_client::{Connection, globals::registry_queue_init};

use crate::wayland::BannerApp;

const DEFAULT_ERROR_FILE: &str = "/tmp/mango-err.log";

fn print_usage() {
    eprintln!("Usage:");
    eprintln!(
        "  mlint <file>                          Show static banner from file, wait for SIGTERM"
    );
    eprintln!(
        "  mlint --watch [config] [--errors file] Watch config for changes, auto-reload & show errors"
    );
    eprintln!();
    eprintln!("Watch mode options:");
    eprintln!("  --watch <config>     Config file to watch (default: ~/.config/mango/config.conf)");
    eprintln!(
        "  --errors <file>      Error file written by MangoWC (default: {DEFAULT_ERROR_FILE})"
    );
    eprintln!();
    eprintln!("Examples:");
    eprintln!("  mlint --watch");
    eprintln!("  mlint --watch ~/.config/mango/config.conf");
    eprintln!("  mlint --watch ~/.config/mango/config.conf --errors /tmp/mango-err.log");
    eprintln!("  mlint /tmp/mango-err.log");
}

fn default_config_path() -> PathBuf {
    if let Ok(home) = env::var("HOME") {
        let path = PathBuf::from(home).join(".config/mango/config.conf");
        if path.exists() {
            return path;
        }
    }
    PathBuf::from("/etc/mango/config.conf")
}

fn main() {
    unsafe {
        std::env::set_var("RUST_BACKTRACE", "full");
    }

    std::panic::set_hook(Box::new(|info| {
        eprintln!("\n=== mlint PANIC ===");
        eprintln!("{info}");
        eprintln!(
            "\nBacktrace:\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        eprintln!("=== END PANIC ===\n");
    }));

    env_logger::init();

    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    match args[1].as_str() {
        "--help" | "-h" => {
            print_usage();
            process::exit(0);
        }
        "--watch" | "-w" => {
            let config_path = if args.len() > 2 && !args[2].starts_with('-') {
                PathBuf::from(&args[2])
            } else {
                default_config_path()
            };

            let mut error_file = PathBuf::from(DEFAULT_ERROR_FILE);
            for i in 2..args.len() {
                if args[i] == "--errors" && i + 1 < args.len() {
                    error_file = PathBuf::from(&args[i + 1]);
                }
            }

            run_watch(config_path, error_file);
        }
        _ => {
            let path = PathBuf::from(&args[1]);
            let error_text = match fs::read_to_string(&path) {
                Ok(text) => text.trim().to_string(),
                Err(e) => {
                    eprintln!("mlint: failed to read '{}': {e}", path.display());
                    process::exit(1);
                }
            };

            if error_text.is_empty() {
                eprintln!("mlint: error file is empty, nothing to display");
                process::exit(0);
            }

            run_banner(error_text);
        }
    }
}

static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

extern "C" fn handle_sigterm(_sig: libc::c_int) {
    RUNNING.store(false, std::sync::atomic::Ordering::Relaxed);
}

extern "C" fn handle_crash(sig: libc::c_int) {
    let msg = match sig {
        6 => b"\nmlint: KILLED BY SIGABRT (Wayland protocol error!)\n" as &[u8],
        11 => b"\nmlint: KILLED BY SIGSEGV (segmentation fault!)\n" as &[u8],
        _ => b"\nmlint: KILLED BY UNKNOWN SIGNAL\n" as &[u8],
    };
    unsafe {
        libc::write(2, msg.as_ptr() as *const libc::c_void, msg.len());
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

fn install_signal_handlers() {
    unsafe {
        libc::signal(
            libc::SIGTERM,
            handle_sigterm as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            handle_sigterm as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGABRT,
            handle_crash as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGSEGV,
            handle_crash as *const () as libc::sighandler_t,
        );
    }
}

fn run_banner(error_text: String) {
    let conn = Connection::connect_to_env().unwrap_or_else(|e| {
        eprintln!("mlint: failed to connect to Wayland: {e}");
        process::exit(1);
    });

    let (globals, mut event_queue) = registry_queue_init(&conn).unwrap();
    let qh = event_queue.handle();

    let mut app = BannerApp::new(&globals, &qh, error_text, true);

    install_signal_handlers();

    log::info!("mlint: displaying error banner (SIGTERM to exit)");

    loop {
        event_queue.blocking_dispatch(&mut app).unwrap_or_else(|e| {
            eprintln!("mlint: Wayland dispatch error: {e}");
            process::exit(1);
        });

        if app.exit || !RUNNING.load(std::sync::atomic::Ordering::Relaxed) {
            log::info!("mlint: shutting down");
            break;
        }
    }
}

fn parse_source_directives(config_path: &Path) -> Result<Vec<PathBuf>, String> {
    let content = fs::read_to_string(config_path)
        .map_err(|e| format!("Failed to read {}: {}", config_path.display(), e))?;

    let config_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
    let mut includes = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }

        if let Some(pos) = trimmed
            .find("source=")
            .or_else(|| trimmed.find("source-optional="))
        {
            let after_equals = if trimmed[pos..].starts_with("source-optional=") {
                &trimmed[pos + 16..]
            } else {
                &trimmed[pos + 7..]
            };

            let path_part = if let Some(hash_pos) = after_equals.find('#') {
                &after_equals[..hash_pos]
            } else {
                after_equals
            };

            let path_part = path_part.trim();

            let path_str = if (path_part.starts_with('"') && path_part.ends_with('"'))
                || (path_part.starts_with('\'') && path_part.ends_with('\''))
            {
                &path_part[1..path_part.len() - 1]
            } else {
                path_part
            };

            if path_str.is_empty() {
                continue;
            }

            let path = if path_str.starts_with('/') {
                PathBuf::from(path_str)
            } else {
                config_dir.join(path_str)
            };

            if let Ok(canonical) = fs::canonicalize(&path) {
                includes.push(canonical);
            } else if path.exists() {
                includes.push(path);
            }
        }
    }

    Ok(includes)
}

fn discover_all_includes(config_path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut discovered = Vec::new();
    let mut visited = HashSet::new();
    let mut to_process = vec![config_path.to_path_buf()];

    while let Some(path) = to_process.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }

        if let Ok(includes) = parse_source_directives(&path) {
            for include in includes {
                if include.exists() {
                    discovered.push(include.clone());
                    to_process.push(include);
                }
            }
        }
    }

    Ok(discovered)
}

fn run_watch(config_path: PathBuf, _error_file: PathBuf) {
    if !config_path.exists() {
        eprintln!(
            "mlint: config file '{}' does not exist",
            config_path.display()
        );
        process::exit(1);
    }

    let conn = Connection::connect_to_env().unwrap_or_else(|e| {
        eprintln!("mlint: failed to connect to Wayland: {e}");
        process::exit(1);
    });

    let (globals, mut event_queue) = registry_queue_init(&conn).unwrap();
    let qh = event_queue.handle();

    let initial_errors = check_config(&config_path);

    let mut app = BannerApp::new(
        &globals,
        &qh,
        initial_errors.clone(),
        !initial_errors.is_empty(),
    );

    install_signal_handlers();

    if !initial_errors.is_empty() {}

    let mut banner_visible = !initial_errors.is_empty();
    let mut current_errors = initial_errors;

    let mut pipe_fds = [-1; 2];
    unsafe {
        if libc::pipe2(pipe_fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) < 0 {
            eprintln!("mlint: failed to create pipe");
            process::exit(1);
        }
    }
    let pipe_read = pipe_fds[0];
    let pipe_write = pipe_fds[1];

    let mut watched_files = vec![config_path.clone()];
    if let Ok(includes) = discover_all_includes(&config_path) {
        watched_files.extend(includes);
    }

    eprintln!("mlint: watching {} file(s):", watched_files.len());
    for file in &watched_files {
        eprintln!("  - {}", file.display());
    }

    let watched_filenames: HashSet<_> = watched_files
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_owned()))
        .collect();

    use notify::{RecursiveMode, Watcher};
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            if event.kind.is_modify() || event.kind.is_create() {
                if event.paths.iter().any(|p| {
                    if let Some(fname) = p.file_name() {
                        watched_filenames.contains(fname)
                    } else {
                        false
                    }
                }) {
                    unsafe {
                        let buf = [1u8];
                        libc::write(pipe_write, buf.as_ptr() as *const libc::c_void, 1);
                    }
                }
            }
        }
    })
    .unwrap_or_else(|e| {
        eprintln!("mlint: failed to create watcher: {e}");
        process::exit(1);
    });

    let parent_dirs: HashSet<_> = watched_files
        .iter()
        .filter_map(|p| p.parent().map(|d| d.to_owned()))
        .collect();

    for dir in &parent_dirs {
        watcher
            .watch(dir, RecursiveMode::NonRecursive)
            .unwrap_or_else(|e| {
                eprintln!("mlint: failed to watch '{}': {e}", dir.display());
                process::exit(1);
            });
    }

    let wayland_fd = {
        use std::os::fd::AsRawFd;
        conn.as_fd().as_raw_fd()
    };

    let mut last_event_time = Instant::now() - Duration::from_secs(10);
    let debounce_interval = Duration::from_millis(150);

    loop {
        if !RUNNING.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }

        let _ = conn.flush();

        let guard = loop {
            match event_queue.prepare_read() {
                Some(guard) => break guard,
                None => {
                    let dispatched = event_queue.dispatch_pending(&mut app).unwrap_or_else(|e| {
                        eprintln!("mlint: Wayland dispatch error: {e}");
                        process::exit(1);
                    });
                    if dispatched == 0 {
                        eprintln!(
                            "mlint: WARNING: prepare_read() returned None, but dispatch_pending() returned 0!"
                        );
                        break event_queue.prepare_read().unwrap();
                    }
                }
            }
        };

        let mut pollfds = [
            libc::pollfd {
                fd: wayland_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: pipe_read,
                events: libc::POLLIN,
                revents: 0,
            },
        ];

        let ret = unsafe { libc::poll(pollfds.as_mut_ptr(), 2, -1) };

        if ret > 0 {
            if (pollfds[0].revents & (libc::POLLERR | libc::POLLHUP)) != 0 {
                eprintln!("mlint: Wayland connection lost or poll error");
                break;
            }

            if (pollfds[0].revents & libc::POLLIN) != 0 {
                if let Err(e) = guard.read() {
                    eprintln!("mlint: Wayland read error: {e}");
                    break;
                }
            } else {
                drop(guard);
            }

            event_queue.dispatch_pending(&mut app).unwrap_or_else(|e| {
                eprintln!("mlint: Wayland dispatch error: {e}");
                process::exit(1);
            });

            if app.needs_redraw && !app.waiting_for_configure {
                app.draw(&qh);
                let _ = conn.flush();
            }

            if (pollfds[1].revents & libc::POLLIN) != 0 {
                unsafe {
                    let mut buf = [0u8; 32];
                    loop {
                        let bytes_read =
                            libc::read(pipe_read, buf.as_mut_ptr() as *mut libc::c_void, 32);
                        if bytes_read <= 0 {
                            break;
                        }
                    }
                }

                let now = Instant::now();
                if now.duration_since(last_event_time) >= debounce_interval {
                    last_event_time = now;
                    std::thread::sleep(Duration::from_millis(50));

                    eprintln!("mlint: detected change in a watched file, validating config...");
                    let new_errors = check_config(&config_path);
                    if new_errors.is_empty() {
                        trigger_reload();
                    } else if !current_errors.is_empty() {
                    }

                    update_banner(
                        &mut app,
                        &qh,
                        &conn,
                        &new_errors,
                        &mut current_errors,
                        &mut banner_visible,
                    );
                }
            }
        } else {
            drop(guard);
        }

        if app.exit {
            break;
        }
    }

    unsafe {
        libc::close(pipe_read);
        libc::close(pipe_write);
    }
}

fn check_config(config_path: &PathBuf) -> String {
    match Command::new("mango")
        .args(["-p", "-c", config_path.to_str().unwrap()])
        .output()
    {
        Ok(output) => {
            if !output.status.success() || !output.stderr.is_empty() {
                let stripped = strip_ansi_escapes::strip(&output.stderr);
                String::from_utf8_lossy(&stripped).trim().to_string()
            } else {
                String::new()
            }
        }
        Err(e) => {
            eprintln!("mlint: failed to run 'mango -p': {e}");
            format!("Error: failed to execute mango -p ({})", e)
        }
    }
}

fn update_banner(
    app: &mut BannerApp,
    qh: &wayland_client::QueueHandle<BannerApp>,
    conn: &Connection,
    new_errors: &str,
    current_errors: &mut String,
    banner_visible: &mut bool,
) {
    if new_errors == current_errors.as_str() {
        return;
    }

    *current_errors = new_errors.to_string();

    if current_errors.is_empty() {
        if *banner_visible {
            eprintln!("mlint: errors cleared, hiding banner");
            app.set_visible(false, qh);
            *banner_visible = false;
            let _ = conn.flush();
        }
    } else {
        eprintln!("mlint: errors detected, showing banner");
        app.set_visible(true, qh);
        app.update_error(current_errors.clone(), qh);
        *banner_visible = true;
        let _ = conn.flush();
    }
}

fn trigger_reload() {
    match Command::new("mmsg")
        .args(["-s", "-d", "reload_config"])
        .output()
    {
        Ok(output) => {
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                eprintln!("mlint: mmsg reload failed: {stderr}");
            }
        }
        Err(e) => {
            eprintln!("mlint: failed to run mmsg: {e}");
        }
    }
}
