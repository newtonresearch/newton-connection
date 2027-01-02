//! Finds where each dock command ends in the stream from Newton Connection.
//!
//! Over ADSP the Newton needs every command marked as a whole message. Its
//! reads stop at such marks. Without them it can read two commands at once,
//! and then it forgets the second: its check for waiting commands counts only
//! what it hasn't read yet (TADSPEndpoint::nOptMgmt in the MP2000 ROM).
//!
//! A command is `newtdock`, a 4-letter name, the length of its data (big
//! endian), and the data, padded with zeros to a multiple of 4.

use crate::MIN_PIECE;

const START: &[u8] = b"newtdock";
const HEADER: usize = 16;
/// Send long data on once this much has come in.
const CHUNK: usize = 2048;

#[derive(Debug, PartialEq)]
enum State {
    Header,
    Data { left: usize, padding: usize },
    Padding(usize),
    /// The header gives no length: the data ends when the sender pauses.
    UntilPause,
}

pub struct Framer {
    /// Received, not sent yet.
    held: Vec<u8>,
    /// How much of `held` is known to belong to the current command.
    known: usize,
    state: State,
    /// The sender paused in the middle of a command's data.
    paused: bool,
}

/// Bytes to send now, and whether they end a command.
#[derive(Debug, PartialEq)]
pub struct Piece {
    pub data: Vec<u8>,
    pub end: bool,
}

impl Framer {
    pub fn new() -> Self {
        Self { held: Vec::new(), known: 0, state: State::Header, paused: false }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.held.extend_from_slice(data);
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    fn take(&mut self, n: usize, end: bool) -> Option<Piece> {
        self.known = self.known.saturating_sub(n);
        (n > 0).then(|| Piece { data: self.held.drain(..n).collect(), end })
    }

    /// Long data that isn't finished yet: send most of it, but keep enough
    /// back for the last packet to be long enough.
    fn unfinished(&mut self, n: usize, pause: bool) -> Option<Piece> {
        if pause {
            self.take(n, false)
        } else if n >= CHUNK {
            self.take(n - MIN_PIECE, false)
        } else {
            None
        }
    }

    /// The next piece to send, if any. `pause` says that the sender has
    /// stopped for now, so waiting for more is pointless.
    pub fn next(&mut self, pause: bool) -> Option<Piece> {
        loop {
            if self.held.is_empty() {
                return None;
            }
            match self.state {
                State::Header if self.held.starts_with(START) && self.held.len() >= HEADER => {
                    let length = u32::from_be_bytes(self.held[12..16].try_into().unwrap());
                    self.known = HEADER;
                    self.state = if length == u32::MAX {
                        State::UntilPause
                    } else {
                        let left = length as usize;
                        State::Data { left, padding: left.wrapping_neg() % 4 }
                    };
                }
                State::Header => {
                    // Not a command, or not all of its header yet.
                    return match self.held.windows(START.len()).position(|w| w == START) {
                        Some(0) | None => self.unfinished(self.held.len(), pause),
                        Some(n) => self.take(n, false),
                    };
                }
                State::Data { .. } if self.paused && self.held.starts_with(START) => {
                    // Given up half way, as when the user cancels.
                    (self.state, self.known, self.paused) = (State::Header, 0, false);
                }
                State::Data { left, padding } => {
                    let more = left.min(self.held.len() - self.known);
                    self.known += more;
                    self.paused = false;
                    if more == left {
                        self.state = State::Padding(padding);
                        continue;
                    }
                    self.state = State::Data { left: left - more, padding };
                    let piece = self.unfinished(self.known, pause);
                    self.paused = pause;
                    return piece;
                }
                State::Padding(mut left) => {
                    while left > 0 && self.held.get(self.known) == Some(&0) {
                        self.known += 1;
                        left -= 1;
                    }
                    self.state = State::Padding(left);
                    // Newton Connection leaves out the padding of some files.
                    if left == 0 || self.known < self.held.len() || pause {
                        self.state = State::Header;
                        return self.take(self.known, true);
                    }
                    return None;
                }
                State::UntilPause => {
                    self.known = self.held.len();
                    if pause {
                        self.state = State::Header;
                        return self.take(self.known, true);
                    }
                    return self.unfinished(self.known, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &[u8; 4], length: u32, data: &[u8]) -> Vec<u8> {
        [START, name, &length.to_be_bytes(), data].concat()
    }

    /// Feed `input` in pieces of `step`; join what comes out into messages.
    fn run(input: &[u8], step: usize) -> Vec<Vec<u8>> {
        let (mut framer, mut out, mut message) = (Framer::new(), Vec::new(), Vec::new());
        let mut collect = |p: Piece| {
            assert!(p.data.len() >= MIN_PIECE, "short packet");
            message.extend(p.data);
            if p.end {
                out.push(std::mem::take(&mut message));
            }
        };
        for part in input.chunks(step) {
            framer.push(part);
            while let Some(p) = framer.next(false) {
                collect(p);
            }
        }
        while let Some(p) = framer.next(true) {
            collect(p);
        }
        assert!(message.is_empty() && framer.is_empty());
        out
    }

    #[test]
    fn every_command_is_a_message() {
        let long: Vec<u8> = (0..10_001u32).map(|n| n as u8).chain([0; 3]).collect();
        let commands = [
            command(b"pass", 8, b"12345678"),
            command(b"gsto", 0, b""),
            command(b"lpkg", 10_001, &long),
            command(b"stim", 4, &[0, 0, 0, 90]),
            // a file without its padding
            command(b"lpkg", 5, b"abcde"),
            command(b"opdn", 0, b""),
            // data that must not be taken for padding
            command(b"test", 5, &[0; 8]),
            command(b"cgfn", u32::MAX, b"abcdefg"),
        ];
        for step in [1, 7, 16, 1000, 100_000] {
            assert_eq!(run(&commands.concat(), step), commands, "step {step}");
        }
    }

    #[test]
    fn recovers_from_a_cancelled_command() {
        let mut framer = Framer::new();
        framer.push(&command(b"lpkg", 50_000, &[1; 1000]));
        assert_eq!(framer.next(false), None);
        assert!(!framer.next(true).unwrap().end);
        let cancel = command(b"opca", 0, b"");
        framer.push(&cancel);
        assert_eq!(framer.next(false), Some(Piece { data: cancel, end: true }));
    }

    #[test]
    fn passes_on_anything_else() {
        let mut framer = Framer::new();
        framer.push(&[7; 5000]);
        let first = framer.next(false).unwrap();
        assert_eq!((first.data.len(), first.end), (5000 - MIN_PIECE, false));
        assert_eq!(framer.next(false), None);
        assert_eq!(framer.next(true), Some(Piece { data: vec![7; MIN_PIECE], end: false }));
    }
}
