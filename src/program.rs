//! The declared quantised motion program: the canonical input format.
//!
//! A `MotionProgram` is integers only. Every stream declares its own fixed
//! point format (`QFormat`), every key is an absolute value in that
//! format's units, and the whole thing has one canonical byte encoding.
//! Nothing here is a float and nothing here is a BVH file: a BVH reader
//! feeds this type, it does not replace it.
//!
//! ## The declared rules
//!
//! A program is valid, and can be encoded, only if all of these hold:
//!
//! 1. `frame_count` is at least 1 and at most [`MAX_FRAMES`];
//! 2. there is at least one stream, streams are strictly increasing by
//!    channel, and each declares `frac_bits <= 62` with `min <= max`;
//! 3. keys are strictly increasing in `(frame, channel)` order;
//! 4. every declared stream carries a key at frame 0, so no channel's value
//!    is ever undefined;
//! 5. every key names a declared channel, has `frame < frame_count`, and
//!    has a value inside its stream's declared band.
//!
//! Between keys a channel holds its last value. That is a declared
//! interpolation rule, not an accident of the reader.

use alloc::vec::Vec;
use honest_core::{Digest, Sha256, Value};

use crate::error::MotionError;

/// The domain tag written at the head of every canonical program encoding,
/// and therefore hashed into every program digest.
pub const PROGRAM_DOMAIN: &[u8] = b"motion-replay-cert/program/v0";

/// The largest declared frame count. Bounds the memory a resolve needs.
pub const MAX_FRAMES: u64 = 1 << 32;

/// The largest declared fraction width. `1 << 62` still fits an `i64`.
pub const MAX_FRAC_BITS: u8 = 62;

/// A declared fixed-point format for one stream: the stored integer `q`
/// means `q / 2^frac_bits`.
///
/// The format is part of the digest. A program whose digest does not commit
/// to its Q format certifies nothing, because two readers could agree on the
/// integers and disagree on what they mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct QFormat {
    /// Fraction width in bits.
    pub frac_bits: u8,
    /// Lowest declared value, in Q units.
    pub min: i64,
    /// Highest declared value, in Q units.
    pub max: i64,
}

impl QFormat {
    /// Declare a format. Refuses `frac_bits > 62` and `max < min`.
    pub const fn new(frac_bits: u8, min: i64, max: i64) -> Result<Self, MotionError> {
        if frac_bits > MAX_FRAC_BITS || max < min {
            return Err(MotionError::BadFormat);
        }
        Ok(Self {
            frac_bits,
            min,
            max,
        })
    }

    /// The house default: Q16 over `[-32768.0, 32768.0]`, that is
    /// `[-2^31, 2^31]` in Q units.
    pub const fn q16() -> Self {
        Self {
            frac_bits: 16,
            min: -(1_i64 << 31),
            max: 1_i64 << 31,
        }
    }

    /// One whole unit, in Q units.
    pub const fn one(&self) -> i64 {
        1_i64 << self.frac_bits
    }

    /// The declared quantisation band: one Q unit, as an exact rational
    /// `1 / 2^frac_bits`. This is a property of the format alone and never
    /// of the data that passes through it.
    pub fn epsilon(&self) -> Value {
        match Value::ratio(1, 1_u64 << self.frac_bits) {
            Some(v) => v,
            // unreachable: the denominator is never zero
            None => Value::int(0),
        }
    }

    /// Whether `q` is inside the declared band.
    pub const fn contains(&self, q: i64) -> bool {
        q >= self.min && q <= self.max
    }
}

/// One declared stream: a channel and the format its values are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stream {
    /// The channel id.
    pub channel: i32,
    /// The declared format for this channel's values.
    pub q: QFormat,
}

/// One absolute key: `value` takes effect on `frame` and holds until the
/// next key on the same channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Keyframe {
    /// The frame the value takes effect on.
    pub frame: u64,
    /// The channel.
    pub channel: i32,
    /// The absolute value, in the channel's Q units.
    pub value: i64,
}

/// A quantised motion program: declared streams, absolute keys, one frame
/// count. Integers only.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MotionProgram {
    /// How many frames the program runs for.
    pub frame_count: u64,
    /// The declared streams, strictly increasing by channel.
    pub streams: Vec<Stream>,
    /// The keys, strictly increasing in `(frame, channel)` order.
    pub keys: Vec<Keyframe>,
}

impl MotionProgram {
    /// Check every declared rule. Nothing is encoded, hashed or replayed
    /// before this passes.
    pub fn validate(&self) -> Result<(), MotionError> {
        if self.frame_count == 0 || self.streams.is_empty() {
            return Err(MotionError::EmptyProgram);
        }
        if self.frame_count > MAX_FRAMES {
            return Err(MotionError::BadFormat);
        }
        for (i, s) in self.streams.iter().enumerate() {
            if s.q.frac_bits > MAX_FRAC_BITS || s.q.max < s.q.min {
                return Err(MotionError::BadFormat);
            }
            if let Some(prev) = self.streams[..i].last() {
                if prev.channel == s.channel {
                    return Err(MotionError::DuplicateChannel(s.channel));
                }
                if prev.channel > s.channel {
                    return Err(MotionError::UnsortedStreams);
                }
            }
        }
        for w in self.keys.windows(2) {
            if (w[0].frame, w[0].channel) >= (w[1].frame, w[1].channel) {
                return Err(MotionError::UnsortedKeys);
            }
        }
        for s in &self.streams {
            if !self
                .keys
                .iter()
                .any(|k| k.frame == 0 && k.channel == s.channel)
            {
                return Err(MotionError::MissingInitialKey(s.channel));
            }
        }
        for k in &self.keys {
            let s = self
                .streams
                .iter()
                .find(|s| s.channel == k.channel)
                .ok_or(MotionError::UnknownChannel(k.channel))?;
            if k.frame >= self.frame_count {
                return Err(MotionError::FramePastEnd {
                    frame: k.frame,
                    frame_count: self.frame_count,
                });
            }
            if !s.q.contains(k.value) {
                return Err(MotionError::ValueOutOfBand {
                    channel: k.channel,
                    value: k.value,
                });
            }
        }
        Ok(())
    }

    /// The canonical byte encoding: the domain tag, the frame count, the
    /// streams in channel order with their declared formats, then the keys
    /// in `(frame, channel)` order. Every integer little-endian.
    ///
    /// One valid program has exactly one byte string, so two readers that
    /// agree on the bytes agree on the declarations and not only on the
    /// values.
    pub fn encode(&self) -> Result<Vec<u8>, MotionError> {
        self.validate()?;
        let mut out = Vec::with_capacity(32 + self.streams.len() * 21 + self.keys.len() * 20);
        out.extend_from_slice(PROGRAM_DOMAIN);
        out.extend_from_slice(&self.frame_count.to_le_bytes());
        out.extend_from_slice(&(self.streams.len() as u64).to_le_bytes());
        for s in &self.streams {
            out.extend_from_slice(&s.channel.to_le_bytes());
            out.push(s.q.frac_bits);
            out.extend_from_slice(&s.q.min.to_le_bytes());
            out.extend_from_slice(&s.q.max.to_le_bytes());
        }
        out.extend_from_slice(&(self.keys.len() as u64).to_le_bytes());
        for k in &self.keys {
            out.extend_from_slice(&k.frame.to_le_bytes());
            out.extend_from_slice(&k.channel.to_le_bytes());
            out.extend_from_slice(&k.value.to_le_bytes());
        }
        Ok(out)
    }

    /// `SHA-256` of the canonical encoding. Commits to the frame count, the
    /// declared formats and every key.
    pub fn digest(&self) -> Result<Digest, MotionError> {
        let bytes = self.encode()?;
        Ok(Sha256::digest_parts(&[&bytes]))
    }
}
