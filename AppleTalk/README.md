# Dock-AppleTalk

The helper that lets a Newton dock with Newton Connection over AppleTalk, using
the AppleTalk option that is already in the Newton's Dock app. Works with a real
MessagePad 2000 on Wi-Fi.

It advertises the Mac on the network as a dock (`<name>:Docker@*`), accepts the
Newton's ADSP connection, and passes the data to Newton Connection's TCP port
(3679). macOS no longer has AppleTalk, so that part comes from
[TailTalk](https://github.com/FeralFirmware/TailTalk), with
[changes for Newtons](https://github.com/FeralFirmware/TailTalk/pull/119).

## Use

Newton Connection builds and runs it: Preferences > AppleTalk. Its log is
`~/Library/Logs/Newton Connection/AppleTalk.log`. To run it by hand:

    cargo build --release
    target/release/dock-appletalk --interfaces       # which can be used?
    sudo target/release/dock-appletalk --browse      # what is on the network?
    sudo target/release/dock-appletalk

It uses the wired interface that is on the same network as the Wi-Fi, if there
is one, and otherwise the Wi-Fi. `-i` chooses another. The `sudo` is for
`/dev/bpf*`; Wireshark's ChmodBPF makes it unnecessary. `RUST_LOG=debug` in
front of the command (after `sudo`) shows more.

A Newton on Wi-Fi can't open a connection to a Mac that is only wired: Ethernet
pads the short answers, and the Newton drops those. So those answers go over the
Mac's Wi-Fi, and everything else over the cable.

## Test

    cargo test
    cargo run --example rig      # for Einstein: dock over TCP/IP to port 3680

## Notes

- `src/lib.rs` is the reusable part, `src/main.rs` the command line.
- A lost packet costs about a quarter of a second to the Newton, and up to 5 seconds from it (its own fixed resend time).
- `tools/nbp-probe.py` finds out which AppleTalk replies a Newton accepts, if one can't find the Mac.
- GPL-3.0, like TailTalk.
