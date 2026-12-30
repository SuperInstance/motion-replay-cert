//! # motion-replay-cert
//!
//! Replay-agreement contracts for animation, on the family's proven
//! mechanisms (`honest-core`, `tick-tape`, `actor-clocks`).
//!
//! Three things the estate did not have, and that this crate adds:
//!
//! 1. **A declared quantised motion-program type.** [`MotionProgram`] is
//!    integers only: per-stream fixed-point formats, absolute keys, one frame
//!    count, one canonical byte encoding and one digest that commits to the
//!    formats as well as the values. A BVH reader feeds this type; it does not
//!    replace it.
//! 2. **A float-to-declared-Q adapter with outward rounding.** [`quantize()`]
//!    turns an engine's `f64` into a declared Q integer together with the exact
//!    enclosure of the true value, in `i128`, with no float arithmetic and no
//!    clamping.
//! 3. **An animation-domain agreement report.** [`AgreementReport`] says which
//!    increment first diverged and under which clock-offset model, and states
//!    the admissible offset set solved by an integer temporal network.
//!
//! ## What this crate does not claim
//!
//! It does not make any engine deterministic, it runs no simulation, it
//! certifies no physics, IK, skinning, retargeting or blending, and it never
//! emits a certificate for an undeclared format or an absent bound. The
//! output is *agreement within a clock-offset set and a declared band*.
//! A report whose logs cannot be reconciled says `REFUSE-INCONSISTENT`.
//!
//! ```
//! use motion_replay_cert::{quantize, Keyframe, MotionProgram, QFormat, Stream};
//!
//! let q = QFormat::q16();
//! let program = MotionProgram {
//!     frame_count: 4,
//!     streams: vec![Stream { channel: 0, q }],
//!     keys: vec![
//!         Keyframe { frame: 0, channel: 0, value: 0 },
//!         Keyframe { frame: 2, channel: 0, value: 65_536 },
//!     ],
//! };
//! assert_eq!(program.digest().unwrap().len(), 32);
//!
//! // an engine's f64 reading becomes an enclosure, never a bare point
//! let reading = quantize(0.1, &q).unwrap();
//! assert!(reading.lo <= reading.q && reading.q <= reading.hi);
//! assert!(reading.width() <= 1);
//! ```
#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod agreement;
pub mod error;
pub mod json;
pub mod program;
pub mod quantize;
pub mod replay;
pub mod resolve;
pub mod synth;

pub use agreement::{
    admissible_offsets, AgreementReport, ClaimClass, EventLog, LoggedEvent, OffsetModel,
    OffsetSolution, Reader, CHECKED, REPORT_SCHEMA,
};
pub use error::MotionError;
pub use json::Json;
pub use program::{
    Keyframe, MotionProgram, QFormat, Stream, MAX_FRAC_BITS, MAX_FRAMES, PROGRAM_DOMAIN,
};
pub use quantize::{quantize, Quantized};
pub use replay::{
    checkpoint_log, compare_programs, first_divergence, log_chain_for, Divergence,
    ProgramComparison, ProgramWorld, LOG_DOMAIN,
};
pub use resolve::{Resolved, FRAME_DOMAIN, WINDOW_DOMAIN};
pub use synth::{
    adversarial_readers, events, experiment_model, experiment_readers, jittered_log,
    program as synthetic_program, SplitMix64, EXPERIMENT_BREAK, EXPERIMENT_CHANNELS,
    EXPERIMENT_FRAMES, EXPERIMENT_JITTER, EXPERIMENT_KEYS, EXPERIMENT_OFFSET, EXPERIMENT_WINDOW,
    SEED,
};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
