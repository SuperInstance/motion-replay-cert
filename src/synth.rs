//! Seeded synthetic programs and event logs, for the bounded-agreement
//! experiment.
//!
//! Everything here is `SIMULATED` by construction and reproducible from a
//! seed: the same seed gives the same program and the same jittered log on
//! any machine. Nothing here reads a file, a clock or a random device.
//!
//! The experiment fixtures at the bottom are the pre-registered cases: one
//! pair of logs that a declared clock offset does explain, and one pair that
//! no declared offset can explain. The second is the kill case — the tool must
//! answer `REFUSE-INCONSISTENT` on it.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use honest_core::{ClockId, Provenance};

use crate::agreement::{EventLog, LoggedEvent, OffsetModel, Reader};
use crate::error::MotionError;
use crate::program::{Keyframe, MotionProgram, QFormat, Stream, MAX_FRAMES};

/// The house seed. Changing it changes every downstream golden digest, so it
/// is part of the contract.
pub const SEED: u64 = 0x0123_4567_89AB_CDEF;

/// Frames in the experiment's program.
pub const EXPERIMENT_FRAMES: u64 = 240;
/// Channels in the experiment's program.
pub const EXPERIMENT_CHANNELS: u32 = 4;
/// Keys per channel in the experiment's program.
pub const EXPERIMENT_KEYS: u32 = 6;
/// The systematic clock offset the second reader's log is generated with.
pub const EXPERIMENT_OFFSET: i64 = 7;
/// The seeded jitter, in frames either way.
pub const EXPERIMENT_JITTER: i64 = 1;
/// How far one observation is pushed in the adversarial pair. It has to
/// exceed `2 * observation_half_width + declared range` to be unexplainable.
pub const EXPERIMENT_BREAK: i64 = 40;
/// The fingerprint window the experiment reports in.
pub const EXPERIMENT_WINDOW: u64 = 16;

/// SplitMix64: a small, fully specified generator, so a seed means the same
/// stream everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    /// Start a stream from `seed`.
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `[lo, hi]`, inclusive. Returns `lo` when the range is
    /// empty or wider than `i64`.
    pub fn next_i64_in(&mut self, lo: i64, hi: i64) -> i64 {
        if hi <= lo {
            return lo;
        }
        let span = (hi as i128 - lo as i128) as u128 + 1;
        if span > i128::from(i64::MAX) as u128 {
            return lo;
        }
        let r = u128::from(self.next_u64()) % span;
        lo + r as i64
    }
}

/// A seeded program: `channels` Q16 streams, each with `keys_per_channel`
/// keys at distinct frames (always including frame 0), over `frames` frames.
pub fn program(
    seed: u64,
    frames: u64,
    channels: u32,
    keys_per_channel: u32,
) -> Result<MotionProgram, MotionError> {
    if !(2..=MAX_FRAMES).contains(&frames) {
        return Err(MotionError::BadFormat);
    }
    if channels == 0 {
        return Err(MotionError::EmptyProgram);
    }
    let keys = keys_per_channel.max(1);
    if u64::from(keys) > frames {
        return Err(MotionError::BadFormat);
    }

    let q = QFormat::q16();
    let mut rng = SplitMix64::new(seed);
    let mut streams = Vec::with_capacity(channels as usize);
    let mut all: Vec<Keyframe> = Vec::new();
    for c in 0..channels {
        let channel = c as i32;
        streams.push(Stream { channel, q });
        let mut used: Vec<u64> = Vec::with_capacity(keys as usize);
        used.push(0);
        let mut guard = 0u32;
        while used.len() < keys as usize {
            let f = rng.next_i64_in(1, frames as i64 - 1) as u64;
            if !used.contains(&f) {
                used.push(f);
            }
            guard += 1;
            if guard > 100_000 {
                return Err(MotionError::BadFormat);
            }
        }
        used.sort_unstable();
        for f in used {
            all.push(Keyframe {
                frame: f,
                channel,
                value: rng.next_i64_in(-(1 << 20), 1 << 20),
            });
        }
    }
    all.sort_by_key(|k| (k.frame, k.channel));
    let p = MotionProgram {
        frame_count: frames,
        streams,
        keys: all,
    };
    p.validate()?;
    Ok(p)
}

/// The program's motion events: every frame that carries at least one key,
/// in frame order, numbered from 0.
pub fn events(p: &MotionProgram) -> Vec<LoggedEvent> {
    let mut frames: Vec<u64> = p.keys.iter().map(|k| k.frame).collect();
    frames.sort_unstable();
    frames.dedup();
    frames
        .into_iter()
        .enumerate()
        .map(|(i, f)| LoggedEvent {
            event: i as u32,
            frame: f as i64,
        })
        .collect()
}

/// One reader's log: every event, seen at `true frame + offset`, plus a
/// seeded jitter of up to `jitter` frames either way.
pub fn jittered_log(
    p: &MotionProgram,
    clock: ClockId,
    source: &str,
    offset: i64,
    jitter: i64,
    seed: u64,
) -> EventLog {
    let mut rng = SplitMix64::new(seed);
    let jitter = jitter.max(0);
    let logged = events(p)
        .into_iter()
        .map(|e| LoggedEvent {
            event: e.event,
            frame: e.frame + offset + rng.next_i64_in(-jitter, jitter),
        })
        .collect();
    EventLog {
        clock,
        source: String::from(source),
        provenance: Provenance::Simulated,
        events: logged,
    }
}

/// The declared clock-offset model the experiment runs under: an offset
/// range of ±16 frames, an observation window of ±1 frame, and at least one
/// frame between consecutive events.
pub fn experiment_model() -> Result<OffsetModel, MotionError> {
    OffsetModel::new(-16, 16, 1, 1)
}

/// The consistent pair: two readers of one seeded program, the second on a
/// clock offset of +7 frames with ±1 frame of jitter.
pub fn experiment_readers(seed: u64) -> Result<(Vec<Reader>, OffsetModel), MotionError> {
    let p = program(
        seed,
        EXPERIMENT_FRAMES,
        EXPERIMENT_CHANNELS,
        EXPERIMENT_KEYS,
    )?;
    let model = experiment_model()?;
    let a = jittered_log(
        &p,
        ClockId(0),
        "reader-a",
        0,
        EXPERIMENT_JITTER,
        seed ^ 0xA5A5,
    );
    let b = jittered_log(
        &p,
        ClockId(1),
        "reader-b",
        EXPERIMENT_OFFSET,
        EXPERIMENT_JITTER,
        seed ^ 0x5A5A,
    );
    let readers = vec![
        Reader {
            name: String::from("reader-a"),
            program: p.clone(),
            log: a,
        },
        Reader {
            name: String::from("reader-b"),
            program: p,
            log: b,
        },
    ];
    Ok((readers, model))
}

/// The adversarial pair: the same experiment with one observation pushed
/// further than any declared offset can explain. The tool must answer
/// `REFUSE-INCONSISTENT` on this.
pub fn adversarial_readers(seed: u64) -> Result<(Vec<Reader>, OffsetModel), MotionError> {
    let (mut readers, model) = experiment_readers(seed)?;
    let idx = readers[1].log.events.len() / 2;
    readers[1].log.events[idx].frame += EXPERIMENT_BREAK;
    Ok((readers, model))
}
