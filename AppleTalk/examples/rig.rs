//! Dock an emulated Newton through the AppleTalk bridge, without a real
//! AppleTalk network: TCP (from Einstein) -> ADSP -> pretend cable -> the
//! bridge -> TCP (Newton Connection).
//!
//!     cargo run --example rig -- [listen address] [lose every n-th packet]

#[path = "../tests/cable.rs"]
mod cable;

use dock_appletalk::{Config, DOCK_PORT, pump, serve};
use tailtalk::adsp::{Adsp, AdspAddress};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let mut args = std::env::args().skip(1);
    let listen = args.next().unwrap_or_else(|| "127.0.0.1:3680".into());
    let cable = cable::Cable::new(args.next().map_or(Ok(0), |n| n.parse())?);

    let mac = cable.host(1).await;
    let target = ([127, 0, 0, 1], DOCK_PORT).into();
    tokio::spawn(async move {
        serve(&mac.ddp, &mac.nbp, Config { name: "Rig".into(), target }).await
    });
    let newton = cable.host(2).await;
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    println!("listening on {listen}");
    loop {
        let (tcp, _) = listener.accept().await?;
        let found = newton.nbp.lookup("=:Docker@*".try_into().unwrap()).await?;
        let Some(t) = found.first() else {
            println!("no dock service found");
            continue;
        };
        println!("found {}", t.entity_name);
        let to = AdspAddress {
            network_number: t.network_number,
            node_number: t.node_id,
            socket_number: t.socket_number,
        };
        let adsp = Adsp::connect(&newton.ddp, to).await?;
        println!("session over: {:?}", pump(adsp, tcp).await);
    }
}
