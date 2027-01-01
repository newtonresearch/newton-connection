//! A pretend Ethernet cable, and AppleTalk stacks that share it. Adapted from
//! TailTalk's own ADSP tests. Used by the tests and by examples/rig.rs.
#![allow(dead_code)]

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use tailtalk::{
    DataLinkPacket, DataLinkProtocol, OutboundHandle,
    addressing::{Addressing, Node},
    ddp::{DdpHandle, DdpProcessor},
    nbp::{Nbp, NbpHandle},
    route_table::{LearningMode, RouteTable},
};
use tailtalk_packets::aarp::AddressSource::EtherTalkPhase2;
use tokio::sync::{broadcast, mpsc};

/// The host number that stands for the Newton.
pub const NEWTON: u8 = 2;

type Frame = (Arc<DataLinkPacket>, [u8; 6]);

#[derive(Clone)]
pub struct Cable {
    tx: broadcast::Sender<Frame>,
    frames: Arc<AtomicU64>,
    /// Lose every n-th DDP frame; 0 for none.
    lose_every: u64,
}

pub struct Host {
    pub ddp: DdpHandle,
    pub nbp: NbpHandle,
}

/// What a real Newton on Wi-Fi does with a DDP packet sent from Ethernet. Its
/// length must match the frame's, so padded ones are lost: under 46 bytes less
/// the SNAP header, or 4 fewer with a tag (TDDP::ReadLong in the ROM). Packets
/// that open an ADSP connection must have exactly 8 bytes after the header
/// (TADSP::OpenConnection).
fn newton_accepts(ddp: &[u8]) -> bool {
    let opens = ddp[12] == 7 && ddp.len() > 25 && matches!(ddp[25], 0x81..=0x84);
    ddp.len() >= 34 && (!opens || ddp.len() == 34)
}

impl Cable {
    pub fn new(lose_every: u64) -> Self {
        Self { tx: broadcast::channel(1024).0, frames: Arc::default(), lose_every }
    }

    pub async fn host(&self, last: u8) -> Host {
        let mac = [0, 1, 2, 3, 4, last];
        let (out_tx, mut out_rx) = mpsc::channel(100);
        let outbound = OutboundHandle::new(out_tx);
        let cable = self.clone();
        tokio::spawn(async move {
            while let Some(packet) = out_rx.recv().await {
                if cable.lose_every > 0 && matches!(packet.protocol, DataLinkProtocol::Ddp) {
                    let n = cable.frames.fetch_add(1, Ordering::Relaxed) + 1;
                    if n % cable.lose_every == 0 {
                        continue;
                    }
                }
                let _ = cable.tx.send((Arc::new(packet), mac));
            }
        });

        let addressing = Addressing::spawn(Some(mac), outbound.clone(), None, EtherTalkPhase2);
        let routes = RouteTable::new(LearningMode::Static);
        let ddp = DdpProcessor::spawn(Some(addressing.clone()), None, outbound, routes.clone());

        let mut rx = self.tx.subscribe();
        let (to_ddp, to_addressing) = (ddp.clone(), addressing.clone());
        tokio::spawn(async move {
            loop {
                let (packet, from) = match rx.recv().await {
                    Ok(frame) => frame,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                };
                let Node::EtherTalkPhase2(to) = packet.dest_node else { continue };
                if last == NEWTON
                    && matches!(packet.protocol, DataLinkProtocol::Ddp)
                    && !newton_accepts(&packet.payload)
                {
                    continue;
                }
                if from == mac || (to != mac && !Addressing::is_broadcast_mac(to, EtherTalkPhase2)) {
                    continue;
                }
                match packet.protocol {
                    DataLinkProtocol::Ddp => {
                        let _ = to_ddp.received_pkt(&packet.payload, EtherTalkPhase2, from);
                    }
                    DataLinkProtocol::Aarp => {
                        let _ = to_addressing.received_pkt(&packet.payload, EtherTalkPhase2);
                    }
                    _ => {}
                }
            }
        });
        addressing.addr().await.expect("AppleTalk address");
        let nbp = Nbp::spawn(&ddp, Some(addressing), None, routes).await;
        Host { ddp, nbp }
    }
}
