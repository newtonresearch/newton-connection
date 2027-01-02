#[path = "cable.rs"]
mod cable;

use std::{net::SocketAddr, time::Duration};

use cable::{Cable, Host};
use dock_appletalk::{Config, serve};
use tailtalk::adsp::{Adsp, AdspAddress, AdspStream};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

const LIMIT: Duration = Duration::from_secs(40);

async fn desktop(cable: &Cable, target: SocketAddr) {
    let host = cable.host(1).await;
    tokio::spawn(async move {
        serve(&host.ddp, &host.nbp, Config { name: "Mac".into(), target }).await
    });
}

/// What the Dock app does: find the name, connect to it.
async fn dock(newton: &Host) -> AdspStream {
    for _ in 0..10 {
        let found = newton.nbp.lookup("=:Docker@*".try_into().unwrap()).await.unwrap();
        if let Some(t) = found.first() {
            assert_eq!(t.entity_name.to_string(), "Mac:Docker@*");
            let to = AdspAddress {
                network_number: t.network_number,
                node_number: t.node_id,
                socket_number: t.socket_number,
            };
            return Adsp::connect(&newton.ddp, to).await.unwrap();
        }
    }
    panic!("name not found");
}

fn pattern(len: usize, seed: usize) -> Vec<u8> {
    (0..len).map(|i| ((i * 31 + i / 251 + seed) % 256) as u8).collect()
}

/// A dock-like exchange: a request, a big answer (a package), a big reply (a
/// backup), then the desktop hangs up right after its last command.
async fn session(lose_every: u64, size: usize) {
    let ncx = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cable = Cable::new(lose_every);
    desktop(&cable, ncx.local_addr().unwrap()).await;
    let newton = cable.host(2).await;

    for round in 0..2 {
        let (package, backup) = (pattern(size, round), pattern(size, round + 7));
        let (package2, backup2) = (package.clone(), backup.clone());
        let server = async {
            let (mut tcp, _) = ncx.accept().await.unwrap();
            let mut hello = [0; 16];
            tcp.read_exact(&mut hello).await.unwrap();
            assert_eq!(&hello, b"newtdockrtdk\0\0\0\x04");
            tcp.write_all(&package).await.unwrap();
            let mut got = vec![0; size];
            tcp.read_exact(&mut got).await.unwrap();
            assert!(got == backup, "backup damaged");
            tcp.write_all(b"newtdockdisc").await.unwrap();
        };
        let client = async {
            let mut adsp = dock(&newton).await;
            adsp.write_all(b"newtdockrtdk\0\0\0\x04").await.unwrap();
            adsp.flush().await.unwrap();
            let mut got = vec![0; size];
            adsp.read_exact(&mut got).await.unwrap();
            assert!(got == package2, "package damaged");
            adsp.write_all(&backup2).await.unwrap();
            adsp.flush().await.unwrap();
            let mut last = Vec::new();
            adsp.read_to_end(&mut last).await.unwrap();
            assert_eq!(last, b"newtdockdisc");
        };
        timeout(LIMIT, async { tokio::join!(server, client) }).await.expect("stuck");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn docks_twice() {
    session(0, 200_000).await;
}

/// Sizes that would leave a few bytes over for a last, too short packet.
#[tokio::test(flavor = "multi_thread")]
async fn sends_no_short_packets() {
    tokio::join!(
        session(0, 573),
        session(0, 2049),
        session(0, 2051),
        session(0, 30_003),
    );
}

/// Newton Connection sends some commands back to back. Each must reach the
/// Newton as its own message, or it overlooks the second one.
#[tokio::test(flavor = "multi_thread")]
async fn commands_stay_separate() {
    let ncx = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cable = Cable::new(0);
    desktop(&cable, ncx.local_addr().unwrap()).await;
    let newton = cable.host(2).await;
    let commands: [Vec<u8>; 3] = [
        b"newtdockpass\0\0\0\x0812345678".to_vec(),
        b"newtdockgsto\0\0\0\0".to_vec(),
        [b"newtdocklpkg\0\0\x27\x10".to_vec(), pattern(10_000, 3)].concat(),
    ];
    let all = commands.concat();
    let exchange = async {
        let (adsp, tcp) = tokio::join!(dock(&newton), ncx.accept());
        let mut tcp = tcp.unwrap().0;
        tcp.write_all(&all).await.unwrap();
        for command in &commands {
            assert!(adsp.read_message().await.unwrap().as_ref() == Some(command));
        }
    };
    timeout(LIMIT, exchange).await.expect("stuck");
}

/// Many loss patterns at once, as each loses different packets.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn survives_lost_packets() {
    let runs: Vec<_> = (11..41).map(|n| (n, tokio::spawn(session(n, 8_000)))).collect();
    for (n, run) in runs {
        assert!(run.await.is_ok(), "failed when losing every {n}th packet");
    }
}

/// With Newton Connection closed, the Newton must be told, not left hanging.
#[tokio::test(flavor = "multi_thread")]
async fn hangs_up_without_desktop() {
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = unused.local_addr().unwrap();
    drop(unused);
    let cable = Cable::new(0);
    desktop(&cable, target).await;
    let newton = cable.host(2).await;
    let mut adsp = dock(&newton).await;
    let n = timeout(LIMIT, adsp.read(&mut [0; 16])).await.expect("stuck").unwrap();
    assert_eq!(n, 0);
}
