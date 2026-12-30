//! Why this crate refused, and the closed vocabulary it maps onto.
//!
//! Every refusal here is computed from the declarations and the exact
//! arithmetic, and names which kind of thing went wrong. The codes are
//! `honest-core`'s closed vocabulary, so a consumer that already reads
//! verdicts from the family reads these without a new parser.

use honest_core::Refusal;

/// A declaration or a reading this crate could not honour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MotionError {
    /// The program declares no frames, or no streams.
    EmptyProgram,
    /// A declared Q format, frame count or offset range is not usable.
    BadFormat,
    /// Two streams declare the same channel.
    DuplicateChannel(i32),
    /// Streams are not in strictly increasing channel order.
    UnsortedStreams,
    /// A stream declares no key at frame 0, so its value before the first
    /// key would be undefined.
    MissingInitialKey(i32),
    /// Keys are not strictly increasing in `(frame, channel)` order.
    UnsortedKeys,
    /// A key names a channel that no stream declares.
    UnknownChannel(i32),
    /// A key's frame is at or past the program's frame count.
    FramePastEnd {
        /// The offending frame.
        frame: u64,
        /// The declared frame count.
        frame_count: u64,
    },
    /// A key's value leaves its stream's declared band.
    ValueOutOfBand {
        /// The channel.
        channel: i32,
        /// The offending value, in Q units.
        value: i64,
    },
    /// A float reading is NaN or infinite.
    NotFinite,
    /// A float reading's outward enclosure leaves the declared band.
    ReadingOutOfBand,
    /// A window length, an observation width or an event gap is not positive.
    NotPositive,
    /// An event log is empty, repeats an event, is out of order, or names a
    /// clock the other log also uses.
    BadLog,
    /// The two logs do not describe the same set of events.
    NotComparable,
    /// An agreement needs exactly two readers.
    ReaderCount(usize),
    /// Exact arithmetic left the range this crate can represent.
    Overflow,
}

impl MotionError {
    /// The `honest-core` refusal this maps to.
    ///
    /// `Malformed` covers everything that violates a declared format rule
    /// (including a float reading whose enclosure leaves the declared band);
    /// `Infeasible` covers arithmetic that cannot be represented at all.
    /// Motion-specific kinds would be new `honest-core` variants, which is
    /// a minor version bump of that crate and not this one's to make.
    pub const fn refusal(self) -> Refusal {
        match self {
            Self::Overflow => Refusal::Infeasible,
            _ => Refusal::Malformed,
        }
    }
}

impl core::fmt::Display for MotionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::EmptyProgram => f.write_str("the program declares no frames or no streams"),
            Self::BadFormat => f.write_str("a declared format, frame count or range is not usable"),
            Self::DuplicateChannel(c) => write!(f, "channel {c} is declared twice"),
            Self::UnsortedStreams => f.write_str("streams are not in increasing channel order"),
            Self::MissingInitialKey(c) => write!(f, "channel {c} has no key at frame 0"),
            Self::UnsortedKeys => f.write_str("keys are not in increasing (frame, channel) order"),
            Self::UnknownChannel(c) => write!(f, "channel {c} is not declared"),
            Self::FramePastEnd { frame, frame_count } => {
                write!(
                    f,
                    "frame {frame} is at or past the frame count {frame_count}"
                )
            }
            Self::ValueOutOfBand { channel, value } => {
                write!(
                    f,
                    "value {value} leaves the declared band of channel {channel}"
                )
            }
            Self::NotFinite => f.write_str("the reading is not a finite number"),
            Self::ReadingOutOfBand => {
                f.write_str("the reading's enclosure leaves the declared band")
            }
            Self::NotPositive => f.write_str("a window, width or gap must be positive"),
            Self::BadLog => {
                f.write_str("an event log is empty, repeated, unordered or shares a clock")
            }
            Self::NotComparable => f.write_str("the two logs do not describe the same events"),
            Self::ReaderCount(n) => write!(f, "an agreement needs exactly two readers, got {n}"),
            Self::Overflow => f.write_str("the exact arithmetic left the representable range"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for MotionError {}
