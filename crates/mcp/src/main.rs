#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod data_cli;
use arknights_mcp::{
    HttpNativeFactory, NativeFactory, Server, ServerOptions, auth::Credentials, http::serve_http,
    run_proxy,
};
use std::{
    env,
    io::{self, BufReader},
    path::PathBuf,
    process::ExitCode,
};

const USAGE: &str = "arknights-mcp [--read-only] [--dry-run] [--data-dir DIR] [--gamedata-dir DIR] [--profile FILE] [--audit-log FILE]
Serve newline-delimited MCP JSON-RPC on stdio (default).
  --http ADDR          Serve Streamable HTTP on a loopback address
  --proxy URL          Bridge stdio to a loopback http://HOST:PORT/mcp service
  --auth-token TOKEN   Explicit bearer credential
  --auth-token-env VAR Read credential from this environment variable
  --token-file PATH    HTTP writes the credential; proxy reads it
  --read-only          Reject battle writes and live replay
  --dry-run            Preview writes without sending game input
  --data-dir DIR       Map pack or resource directory (default ARKNIGHTS_DATA_DIR, then cache)
  --gamedata-dir DIR   ArknightsGameData or intel-pack directory (default ARKNIGHTS_GAMEDATA_DIR, then cache)
  --profile FILE       Player operator & squad preset profile JSON (default ARKNIGHTS_PROFILE, then config dir)
  --audit-log FILE     Append one JSON audit record per tool call
  --hud                Enable the Windows game HUD (default on for HTTP)
  --no-hud             Disable the HUD (default for stdio; neither flag applies to proxy)
  -h, --help           Show this help on stderr
  -V, --version        Show the version on stderr";

fn run() -> io::Result<()> {
    let mut first = env::args_os().skip(1);
    match first.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("pack-data") => return data_cli::pack(first),
        Some("sync-data") => return data_cli::sync(first),
        Some("pack-intel") => return data_cli::pack_intel(first),
        Some("sync-intel") => return data_cli::sync_intel(first),
        _ => {}
    }
    let mut opts = ServerOptions::default();
    let (mut http, mut proxy) = (None, None);
    let mut hud = None;
    let mut credentials = Credentials::default();
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let path = |args: &mut std::iter::Skip<std::env::ArgsOs>| {
            args.next()
                .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with('-'))
                .map(PathBuf::from)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{} needs a path", arg.to_string_lossy()),
                    )
                })
        };
        let value = |args: &mut std::iter::Skip<std::env::ArgsOs>| {
            args.next()
                .and_then(|v| v.into_string().ok())
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{} needs a value", arg.to_string_lossy()),
                    )
                })
        };
        match arg.to_str() {
            Some("--http") => {
                let addr = value(&mut args)?
                    .parse::<std::net::SocketAddr>()
                    .map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidInput, "invalid HTTP socket address")
                    })?;
                if !addr.ip().is_loopback() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "HTTP listener must bind a loopback address",
                    ));
                }
                http = Some(addr);
            }
            Some("--proxy") => proxy = Some(value(&mut args)?),
            Some(flag @ ("--hud" | "--no-hud")) => {
                let enabled = flag == "--hud";
                if hud.replace(enabled).is_some_and(|old| old != enabled) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "--hud and --no-hud are mutually exclusive",
                    ));
                }
            }
            Some("--auth-token") => credentials.token = Some(value(&mut args)?),
            Some("--auth-token-env") => credentials.variable = Some(value(&mut args)?),
            Some("--token-file") => credentials.file = Some(path(&mut args)?),
            Some("--read-only") => opts.read_only = true,
            Some("--dry-run") => opts.dry_run = true,
            Some("--data-dir") => opts.data_dir = Some(path(&mut args)?),
            Some("--gamedata-dir") => opts.gamedata_dir = Some(path(&mut args)?),
            Some("--profile") => opts.profile_path = Some(path(&mut args)?),
            Some("--audit-log") => opts.audit_log = Some(path(&mut args)?),
            Some("--help" | "-h") => {
                eprintln!("{USAGE}\n\n{}", data_cli::USAGE);
                return Ok(());
            }
            Some("--version" | "-V") => {
                eprintln!("arknights-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unknown option {}\n{USAGE}", arg.to_string_lossy()),
                ));
            }
        }
    }
    if let Some(url) = proxy {
        if http.is_some()
            || hud.is_some()
            || opts.read_only
            || opts.dry_run
            || opts.gamedata_dir.is_some()
            || opts.profile_path.is_some()
            || opts.audit_log.is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--proxy is exclusive with --http and server control flags",
            ));
        }
        return run_proxy(
            &url,
            &credentials.resolve(true)?,
            BufReader::new(io::stdin()),
            io::stdout(),
        );
    }
    opts.hud = hud.unwrap_or(http.is_some());
    if let Some(addr) = http {
        let (token, generated) = credentials.resolve_with_source(false)?;
        let server = serve_http(Server::new(HttpNativeFactory, opts)?, addr, token.clone())?;
        credentials.publish(&token)?;
        eprintln!("Listening on http://{}/mcp", server.addr);
        if let Some(path) = credentials.file {
            eprintln!("Token file: {}", path.display());
        } else if generated {
            eprintln!("Bearer token: {token}");
        } else {
            eprintln!("Bearer auth: configured");
        }
        return server.wait();
    }
    Server::new(NativeFactory, opts)?.serve(BufReader::new(io::stdin()), io::stdout().lock())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("arknights-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
