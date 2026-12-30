//! Replay over a motion program, on `tick-tape`'s mechanism.
//!
//! `tick-tape` already owns the fixed-step tape, the hashed checkpoints and
//! the comparison that names the first tick where two logs differ. This module
//! supplies the one thing it does not have: a world that is a motion program.
//!
//! A tape tick is a frame boundary *after* that frame has been applied, so
//! frame 0 is the tape's initial state and frame `f >= 1` is scheduled on
//! tick `f - 1`. With that mapping a tape checkpoint at tick `t` hashes
//! exactly the state of frame `t`.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use honest_core::{Chain, Digest, Sink};
use tick_tape::{compare, log_chain, Tape, World};

use crate::error::MotionError;
use crate::program::{Keyframe, MotionProgram};
use crate::resolve::{Resolved, FRAME_DOMAIN};

/// Domain tag for a checkpoint log chain.
pub const LOG_DOMAIN: &[u8] = b"motion-replay-cert/log/v0";

/// A motion program as a `tick-tape` world: the resolved channel values and
/// the frame they belong to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramWorld {
    channels: Vec<i32>,
    values: Vec<i64>,
    frame: u64,
}

impl ProgramWorld {
    /// The world at frame 0, with every channel's initial key applied.
    pub fn new(p: &MotionProgram) -> Result<Self, MotionError> {
        let r = Resolved::new(p)?;
        let values: Vec<i64> = r.values.iter().map(|v| v[0]).collect();
        Ok(Self {
            channels: r.channels,
            values,
            frame: 0,
        })
    }

    /// The frame this state belongs to.
    pub const fn frame(&self) -> u64 {
        self.frame
    }

    /// The channel values, in channel order.
    pub fn values(&self) -> &[i64] {
        &self.values
    }
}

impl World for ProgramWorld {
    type Input = Keyframe;
    type Snapshot = (u64, Vec<i64>);

    fn step(&mut self, tick: u64, inputs: &[Keyframe]) {
        for k in inputs {
            if let Some(i) = self.channels.iter().position(|c| *c == k.channel) {
                self.values[i] = k.value;
            }
        }
        self.frame = tick + 1;
    }

    fn encode<S: Sink>(&self, out: &mut S) {
        // Byte for byte what `Resolved::frame_digest` hashes, so a tape
        // checkpoint and a frame digest are the same digest.
        out.put(FRAME_DOMAIN);
        out.put(&self.frame.to_le_bytes());
        for v in &self.values {
            out.put(&v.to_le_bytes());
        }
    }

    fn snapshot(&self) -> Self::Snapshot {
        (self.frame, self.values.clone())
    }

    fn restore(&mut self, s: &Self::Snapshot) {
        self.frame = s.0;
        self.values = s.1.clone();
    }
}

/// Run a program on a `tick-tape` tape and return its checkpoint log, keyed
/// by frame. `every` is the checkpoint interval in frames.
pub fn checkpoint_log(p: &MotionProgram, every: u64) -> Result<BTreeMap<u64, Digest>, MotionError> {
    if every == 0 {
        return Err(MotionError::NotPositive);
    }
    let world = ProgramWorld::new(p)?;
    let mut tape = Tape::new(world, every).map_err(|_| MotionError::NotPositive)?;
    for k in &p.keys {
        if k.frame == 0 {
            continue;
        }
        tape.schedule(k.frame - 1, *k)
            .map_err(|_| MotionError::UnsortedKeys)?;
    }
    tape.run_to(p.frame_count.saturating_sub(1));
    Ok(tape.checkpoints().clone())
}

/// Two fingerprint or checkpoint logs compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Divergence {
    /// Every compared entry agrees, and at least one entry was compared.
    pub identical: bool,
    /// Entries present in both logs.
    pub compared: u64,
    /// The least key whose digests differ.
    pub first: Option<u64>,
    /// Entries present in only one log, and therefore not compared.
    pub uncompared: u64,
}

/// Compare two logs and name the first key whose digests differ.
///
/// This is `tick_tape::compare`, re-shaped: the algorithmic pattern is the
/// estate's, not a second implementation of it.
pub fn first_divergence(a: &BTreeMap<u64, Digest>, b: &BTreeMap<u64, Digest>) -> Divergence {
    let c = compare(a, b);
    Divergence {
        identical: c.identical,
        compared: c.common,
        first: c.first_mismatch,
        uncompared: c.uncompared,
    }
}

/// A checkpoint or fingerprint log as one `honest-core` chain, so a whole
/// run is vouched for by a single anchor.
pub fn log_chain_for<'d>(log: &BTreeMap<u64, Digest>, domain: &'d [u8]) -> Chain<'d> {
    log_chain(domain, log)
}

/// What comparing two programs said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProgramComparison {
    /// The window-level comparison.
    pub divergence: Divergence,
    /// The first frame of the first divergent window.
    pub first_divergent_frame: Option<u64>,
    /// The greatest absolute deviation over the whole program, in Q units.
    pub max_abs_deviation: i128,
}

/// Compare two programs' window fingerprints and their resolved values.
pub fn compare_programs(
    a: &MotionProgram,
    b: &MotionProgram,
    window: u64,
) -> Result<ProgramComparison, MotionError> {
    let ra = Resolved::new(a)?;
    let rb = Resolved::new(b)?;
    let wa = ra.windows(window)?;
    let wb = rb.windows(window)?;
    let divergence = first_divergence(&wa, &wb);
    let first_divergent_frame = divergence.first.and_then(|i| i.checked_mul(window));
    let max_abs_deviation = Resolved::max_abs_deviation(&ra, &rb)?;
    Ok(ProgramComparison {
        divergence,
        first_divergent_frame,
        max_abs_deviation,
    })
}
