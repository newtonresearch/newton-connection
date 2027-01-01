//! Advertises a desktop computer to the Newton Dock app over AppleTalk.
//!
//! The Dock app looks for names of type `Docker` and opens an ADSP connection
//! to the one the user picks. The dock protocol runs on top of that as a plain
//! byte stream, the same one Newton Connection already accepts over TCP/IP, so
//! each ADSP connection is passed on to its TCP port.

mod framing;

use std::{io, net::SocketAddr, time::Duration};

use tailtalk::{
    adsp::{Adsp, AdspStream},
    ddp::DdpHandle,
    nbp::{NbpHandle, RegisteredName},
};
use tailtalk_packets::nbp::EntityName;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tracing::{info, warn};

use framing::Framer;

/// The NBP type the Newton ROM looks for, also used by Apple's own software.
pub const DOCK_TYPE: &str = "Docker";
/// Where Newton Connection listens.
pub const DOCK_PORT: u16 = 3679;
/// A packet to the Newton must carry at least this much data: a Newton on
/// Wi-Fi drops packets that Ethernet had to pad.
const MIN_PIECE: usize = tailtalk::adsp::ADSP_MIN_DATA;
/// How long to wait for more before sending what Newton Connection wrote.
const QUIET: Duration = Duration::from_millis(5);
/// NBP names are at most 32 bytes.
const MAX_NAME: usize = 32;

#[derive(Clone, Debug)]
pub struct Config {
    /// The name shown in the Newton's list.
    pub name: String,
    /// The TCP address of the desktop software.
    pub target: SocketAddr,
}

/// Make `name` fit the rules for NBP names: no `:` or `@`, at most 32 bytes,
/// and no `=`, which is a wildcard when it stands alone.
pub fn clean_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        // typographic quotes are common in Mac names; keep to ASCII, which is
        // the same in Mac Roman and on the Newton
        let c = match c {
            '\u{2018}' | '\u{2019}' => '\'',
            ':' | '@' | '=' => '-',
            c if c.is_ascii_graphic() || c == ' ' => c,
            _ => '?',
        };
        if out.len() == MAX_NAME {
            break;
        }
        out.push(c);
    }
    let out = out.trim_end();
    if out.is_empty() { "Newton Connection".into() } else { out.into() }
}

/// Advertise the name and serve docking Newtons, one at a time, until the
/// AppleTalk stack goes away.
pub async fn serve(ddp: &DdpHandle, nbp: &NbpHandle, config: Config) -> anyhow::Result<()> {
    let (socket, mut listener) = Adsp::bind(ddp, None).await?;
    let entity = format!("{}:{DOCK_TYPE}@*", clean_name(&config.name));
    let name: EntityName = entity
        .as_str()
        .try_into()
        .map_err(|e| anyhow::anyhow!("bad name {entity:?}: {e}"))?;
    let registered = RegisteredName { name, sock_num: socket };
    nbp.register(registered.clone()).await?;
    info!("advertising {entity} on socket {socket}");

    let result = loop {
        let adsp = match listener.accept().await {
            Ok(adsp) => adsp,
            Err(e) => break Err(e.into()),
        };
        let from = adsp.remote_addr();
        info!("Newton at {}.{} connected", from.network_number, from.node_number);
        // Not in a task: Newton Connection handles one Newton at a time.
        match TcpStream::connect(config.target).await {
            Ok(tcp) => match pump(adsp, tcp).await {
                Ok((up, down)) => info!("disconnected: {up} bytes from the Newton, {down} to it"),
                Err(e) => warn!("connection lost: {e}"),
            },
            Err(e) => {
                warn!("can't reach Newton Connection at {}: {e}. Is it open?", config.target);
                let _ = adsp.close().await;
            }
        }
    };
    let _ = nbp.unregister(registered).await;
    result
}

/// Copy both ways until one side closes. Returns the bytes copied from ADSP to
/// TCP, and from TCP to ADSP.
pub async fn pump(mut adsp: AdspStream, mut tcp: TcpStream) -> io::Result<(u64, u64)> {
    tcp.set_nodelay(true)?;
    let (mut up, mut down) = (0, 0);
    let (mut from_adsp, mut from_tcp) = ([0u8; 2048], [0u8; 2048]);
    let mut framer = Framer::new();
    let result = loop {
        tokio::select! {
            n = adsp.read_data(&mut from_adsp) => match n {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    if let Err(e) = tcp.write_all(&from_adsp[..n]).await { break Err(e) }
                    up += n as u64;
                }
                Err(e) => break Err(e),
            },
            n = tcp.read(&mut from_tcp) => match n {
                Ok(0) => break send(&mut adsp, &mut framer, true, &mut down).await,
                Ok(n) => {
                    framer.push(&from_tcp[..n]);
                    if let Err(e) = send(&mut adsp, &mut framer, false, &mut down).await { break Err(e) }
                }
                Err(e) => break Err(e),
            },
            _ = tokio::time::sleep(QUIET), if !framer.is_empty() => {
                if let Err(e) = send(&mut adsp, &mut framer, true, &mut down).await { break Err(e) }
            }
        }
    };
    // Closing drops what the Newton hasn't acknowledged, such as the final
    // "disconnect" command, so give that a moment to arrive.
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while matches!(adsp.unacknowledged().await, Ok(n) if n > 0) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let _ = tokio::time::timeout(Duration::from_secs(2), adsp.close()).await;
    result.map(|()| (up, down))
}

/// Send what is ready, marking the end of each command.
async fn send(
    adsp: &mut AdspStream,
    framer: &mut Framer,
    pause: bool,
    down: &mut u64,
) -> io::Result<()> {
    while let Some(piece) = framer.next(pause) {
        adsp.write_all(&piece.data).await?;
        if piece.end { adsp.write_eom().await? } else { adsp.flush().await? }
        *down += piece.data.len() as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name("My\u{2019}s Mac"), "My's Mac");
        assert_eq!(clean_name("a:b@c="), "a-b-c-");
        assert_eq!(clean_name("  "), "Newton Connection");
        assert_eq!(clean_name(&"x".repeat(40)).len(), 32);
    }
}
