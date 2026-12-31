#![cfg_attr(
    all(windows, feature = "gui", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::env;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use powerz_link::config::{Command, Config, usage};
use powerz_link::server::{self, ServerError};
use tracing_subscriber::fmt::Subscriber;
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::util::SubscriberInitExt;

mod cli;
#[cfg(feature = "gui")]
mod gui;

#[derive(Debug, PartialEq)]
enum Launch {
    #[cfg(feature = "gui")]
    Desktop(Option<std::path::PathBuf>),
    Console(Config),
    Help,
}

fn launch(args: Vec<OsString>) -> Result<Launch, String> {
    #[cfg(feature = "gui")]
    match args.as_slice() {
        [] => return Ok(Launch::Desktop(None)),
        [path]
            if std::path::Path::new(path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pzl")) =>
        {
            return Ok(Launch::Desktop(Some(path.into())));
        }
        _ => {}
    }
    let args = args
        .into_iter()
        .map(|arg| arg.into_string().map_err(|_| "命令参数编码无效"))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Config::parse(args)?.map_or(Launch::Help, Launch::Console))
}

fn main() -> ExitCode {
    let cfg = match launch(env::args_os().skip(1).collect()) {
        #[cfg(feature = "gui")]
        Ok(Launch::Desktop(recording)) => {
            return match gui::run(recording) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    attach_console();
                    eprintln!("桌面启动失败：{error}");
                    ExitCode::FAILURE
                }
            };
        }
        Ok(Launch::Console(cfg)) => cfg,
        Ok(Launch::Help) => {
            attach_console();
            return match writeln!(std::io::stdout(), "{}", usage()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        Err(err) => {
            attach_console();
            eprintln!("{err}\n{}", usage());
            return ExitCode::from(2);
        }
    };
    attach_console();
    init_log(cfg.verbose);
    match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(console(cfg)),
        Err(err) => {
            eprintln!("无法启动后台任务：{err}");
            ExitCode::FAILURE
        }
    }
}

async fn console(cfg: Config) -> ExitCode {
    if cfg.command != Command::Run {
        return match cli::run(&cfg).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        };
    }
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut handle = tokio::spawn(server::run(Arc::new(cfg), shutdown_rx));
    tokio::select! {
        result = &mut handle => return finish(result),
        signal = tokio::signal::ctrl_c() => {
            if let Err(err) = signal {
                eprintln!("无法监听退出信号：{err}");
                shutdown_tx.send_replace(true);
                let _ = tokio::time::timeout(Duration::from_secs(3), handle).await;
                return ExitCode::FAILURE;
            }
            shutdown_tx.send_replace(true);
        }
    }
    match tokio::time::timeout(Duration::from_secs(3), handle).await {
        Ok(result) => finish(result),
        Err(_) => {
            eprintln!("等待服务退出超时");
            ExitCode::FAILURE
        }
    }
}

fn init_log(verbose: bool) {
    let level = if verbose { "debug" } else { "info" };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(format!("warn,powerz_link={level}"))
    });
    let subscriber = Subscriber::builder()
        .with_env_filter(filter)
        .with_target(false)
        .with_span_events(FmtSpan::NONE)
        .with_ansi(std::io::stdout().is_terminal())
        .compact()
        .finish();
    let _ = subscriber.try_init();
}

#[cfg(all(windows, feature = "gui", not(debug_assertions)))]
fn attach_console() {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        SetStdHandle,
    };
    // Preserve the caller's redirects when attaching the GUI executable to its parent console.
    unsafe {
        let redirects = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|id| {
            let handle = GetStdHandle(id);
            matches!(GetFileType(handle), FILE_TYPE_PIPE | FILE_TYPE_DISK).then_some((id, handle))
        });
        if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            for (id, handle) in redirects.into_iter().flatten() {
                SetStdHandle(id, handle);
            }
        }
    }
}

#[cfg(not(all(windows, feature = "gui", not(debug_assertions))))]
fn attach_console() {}

fn finish(result: Result<Result<(), ServerError>, tokio::task::JoinError>) -> ExitCode {
    match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(err)) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("服务异常退出：{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatches_console_commands_without_a_window() {
        let parse = |args: &[&str]| launch(args.iter().map(OsString::from).collect());
        assert_eq!(parse(&["--help"]), Ok(Launch::Help));
        for (word, kind) in [
            ("run", Command::Run),
            ("server", Command::Run),
            ("--server", Command::Run),
            ("read", Command::Read),
            ("stat", Command::Stat),
            ("ls", Command::List),
            ("watch", Command::Watch),
            ("-V", Command::Version),
        ] {
            assert!(matches!(parse(&[word]),Ok(Launch::Console(c)) if c.command==kind));
        }
        assert!(
            matches!(parse(&["-s","10","-D"]),Ok(Launch::Console(c)) if c.rate_code()==1 && !c.discovery)
        );
        assert!(parse(&["run", "-p", "0"]).is_err());
        assert!(parse(&["record.csv"]).is_err());
        assert!(parse(&["test.pzl", "-v"]).is_err());
    }

    #[cfg(feature = "gui")]
    #[test]
    fn open_desktop_or_replay() {
        assert_eq!(launch(vec![]), Ok(Launch::Desktop(None)));
        for file in ["测量 01.pzl", "Capture.PZL"] {
            assert_eq!(
                launch(vec![file.into()]),
                Ok(Launch::Desktop(Some(file.into())))
            );
        }
    }

    #[cfg(not(feature = "gui"))]
    #[test]
    fn server_only_defaults_to_run() {
        assert!(matches!(launch(vec![]),Ok(Launch::Console(c)) if c.command==Command::Run));
        assert!(launch(vec!["file.pzl".into()]).is_err());
    }
}
