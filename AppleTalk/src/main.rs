mod interfaces;

use std::{io::Write, net::SocketAddr, path::PathBuf, process::Command};

use anyhow::Context;
use clap::Parser;
use dock_appletalk::{Config, DOCK_PORT, DOCK_TYPE, serve};
use tailtalk::TalkStack;
use tailtalk_packets::nbp::EntityName;
use tokio::signal::unix::{SignalKind, signal};

/// Lets a Newton dock with Newton Connection over AppleTalk.
#[derive(Parser)]
struct Args {
    /// Network interface on the same network as the Newton, such as en0
    /// [default: a wired one on the same network as the Wi-Fi, or the Wi-Fi]
    #[arg(short, long)]
    interface: Option<String>,
    /// Name to show on the Newton [default: this computer's name]
    #[arg(short, long)]
    name: Option<String>,
    /// Where Newton Connection listens
    #[arg(short, long, default_value_t = SocketAddr::from(([127, 0, 0, 1], DOCK_PORT)))]
    target: SocketAddr,
    /// Only list what answers on the AppleTalk network, then quit
    #[arg(long)]
    browse: bool,
    /// Only list the network interfaces that can be used, then quit
    #[arg(long)]
    interfaces: bool,
    /// Once the network is open, go on as this user, without root's rights
    #[arg(long, value_name = "UID:GID", value_parser = parse_user)]
    run_as: Option<(u32, u32)>,
    /// Quit when the process with this number does
    #[arg(long, value_name = "PID", value_parser = clap::value_parser!(i32).range(2..))]
    quit_with: Option<i32>,
    /// Write the log to this file, and a line that starts with "ready" or
    /// "error" and a tab once it is known how starting went. Quits when the file
    /// is deleted or replaced
    #[arg(long, value_name = "FILE")]
    log: Option<PathBuf>,
}

fn parse_user(text: &str) -> Result<(u32, u32), String> {
    let (uid, gid) = text.split_once(':').ok_or("expected UID:GID")?;
    let number = |s: &str| s.parse().map_err(|e| format!("{s}: {e}"));
    Ok((number(uid)?, number(gid)?))
}

/// Give up root's rights for good.
fn become_user((uid, gid): (u32, u32)) -> anyhow::Result<()> {
    // SAFETY: plain system calls; the list of groups outlives the call.
    unsafe {
        if libc::geteuid() != 0 {
            return Ok(());
        }
        let done = libc::setgroups(1, &gid) == 0 && libc::setgid(gid) == 0 && libc::setuid(uid) == 0;
        anyhow::ensure!(done, "can't give up root's rights: {}", std::io::Error::last_os_error());
        anyhow::ensure!(uid == 0 || libc::setuid(0) != 0, "still has root's rights");
    }
    Ok(())
}

fn computer_name() -> String {
    Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default()
}

/// Ask for packets sent to all AppleTalk nodes. A wired interface can simply
/// receive everything, but Wi-Fi passes on only the multicasts asked for.
/// Lasts until the Mac restarts or the interface goes away.
#[cfg(target_os = "macos")]
fn join_appletalk_multicast(interface: &str) -> std::io::Result<()> {
    use std::io::Error;
    const SIOCADDMULTI: libc::c_ulong = 0x8020_6931;
    // struct ifreq: a name, then a sockaddr (length, family, address)
    let mut request = [0u8; 32];
    if interface.len() > 15 {
        return Err(Error::other("bad interface name"));
    }
    request[..interface.len()].copy_from_slice(interface.as_bytes());
    request[16] = 16;
    request[17] = libc::AF_UNSPEC as u8;
    request[18..24].copy_from_slice(&[0x09, 0x00, 0x07, 0xff, 0xff, 0xff]);
    // SAFETY: the socket is closed on every path, and `request` is as large as
    // the struct ifreq that this request reads.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        let result = match libc::ioctl(fd, SIOCADDMULTI, request.as_mut_ptr()) {
            0 => Ok(()),
            _ => Err(Error::last_os_error()),
        };
        libc::close(fd);
        result
    }
}

/// Open the network: the part that needs root. Also returns a description of the
/// interfaces, and whether a Newton on Wi-Fi can connect.
async fn open(wanted: Option<&str>) -> anyhow::Result<(TalkStack, String, bool)> {
    let all = interfaces::connected();
    let default = interfaces::default_route();
    let (main, wifi) = interfaces::choose(&all, wanted, default.as_deref()).with_context(|| {
        match wanted {
            Some(i) => format!("{i} is not connected to a network"),
            None => "this Mac is not connected to a network".into(),
        }
    })?;
    let mut builder = TalkStack::builder().ethernet(&main.device);
    let mut description = format!("{} ({})", main.label, main.device);
    if main.is_wifi() {
        builder = builder.short_packets_via(&main.device);
        #[cfg(target_os = "macos")]
        if let Err(e) = join_appletalk_multicast(&main.device) {
            eprintln!("can't ask for AppleTalk multicasts, so searches may not arrive: {e}");
        }
    } else if let Some(wifi) = &wifi {
        builder = builder.short_packets_via(&wifi.device);
        description += &format!(" and {} ({})", wifi.label, wifi.device);
    }
    let stack = builder.build().await.with_context(|| {
        format!(
            "can't use AppleTalk on {}. It needs access to /dev/bpf*: run with sudo, \
             or install Wireshark's ChmodBPF and log in again",
            main.device
        )
    })?;
    Ok((stack, description, main.is_wifi() || wifi.is_some()))
}

/// Returns when the process `pid` has quit.
async fn has_quit(pid: i32) {
    // SAFETY: signal 0 only checks whether the process exists.
    while unsafe { libc::kill(pid, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// Returns when `path` is no longer the file that `log` has open.
async fn is_gone(path: PathBuf, log: std::fs::File) {
    use std::os::unix::fs::MetadataExt;
    let id = |m: std::io::Result<std::fs::Metadata>| m.ok().map(|m| (m.dev(), m.ino()));
    let ours = id(log.metadata());
    while id(std::fs::metadata(&path)) == ours {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if args.interfaces {
        for i in interfaces::connected() {
            println!("{}\t{}", i.device, i.label);
        }
        return Ok(());
    }

    let opened = open(args.interface.as_deref()).await;
    if let Some(user) = args.run_as {
        become_user(user)?;
    }
    // Only now, so that the file is never opened as root.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info".into());
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    // Before "ready", so that a signal is never missed.
    let mut terminate = signal(SignalKind::terminate())?;
    let mut watched = None;
    let mut status: Box<dyn Write> = match &args.log {
        Some(path) => {
            let file = std::fs::File::create(path).with_context(|| path.display().to_string())?;
            log.with_ansi(false).with_writer(std::sync::Mutex::new(file.try_clone()?)).init();
            watched = Some((path.clone(), file.try_clone()?));
            Box::new(file)
        }
        None => {
            log.init();
            Box::new(std::io::stdout())
        }
    };
    let (stack, interfaces, wifi) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            writeln!(status, "error\t{e:#}")?;
            std::process::exit(1);
        }
    };

    if args.browse {
        let all: EntityName = "=:=@*".try_into().map_err(|e| anyhow::anyhow!("{e}"))?;
        let found = stack.nbp.lookup(all).await?;
        for t in &found {
            println!("{}  {}.{}", t.entity_name, t.network_number, t.node_id);
        }
        println!("{} found", found.len());
        return Ok(());
    }

    let name = args.name.unwrap_or_else(computer_name);
    tracing::info!("waiting for a Newton (service type {DOCK_TYPE}) on {interfaces}");
    let pid = std::process::id();
    let reach = if wifi { "wifi" } else { "wired" };
    writeln!(status, "ready\t{pid}\t{reach}\t{interfaces}\t{}", name.trim())?;
    let config = Config { name, target: args.target };
    let told_to_quit = async {
        let log_gone = async { match watched {
            Some((path, file)) => is_gone(path, file).await,
            None => std::future::pending().await,
        } };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => "interrupted",
            _ = terminate.recv() => "told to stop",
            _ = log_gone => "the log file is gone",
            _ = async { match args.quit_with {
                Some(pid) => has_quit(pid).await,
                None => std::future::pending().await,
            } } => "Newton Connection has quit",
        }
    };
    tokio::select! {
        r = serve(&stack.ddp, &stack.nbp, config) => r,
        reason = told_to_quit => {
            tracing::info!("quitting: {reason}");
            // At once: nothing that is still going on may hold it up.
            std::process::exit(0)
        }
    }
}
