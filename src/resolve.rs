//! Resolving a program to per-frame values, and fingerprinting increments.
//!
//! A program's channels hold their last key between keys, so every frame has
//! a defined value for every channel. A **window fingerprint** hashes the
//! whole increment — every channel's value on every frame of the window —
//! which is what makes "which increment first diverged" answerable at all.
//! A per-frame hash alone cannot say that, because two runs can agree on
//! every boundary frame and still differ inside a window.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use honest_core::{Digest, Sha256};

use crate::error::MotionError;
use crate::program::MotionProgram;

/// Domain tag for a per-frame state digest.
pub const FRAME_DOMAIN: &[u8] = b"motion-replay-cert/frame/v0";

/// Domain tag for a per-window increment digest.
pub const WINDOW_DOMAIN: &[u8] = b"motion-replay-cert/window/v0";

/// A validated program resolved to one value per channel per frame.
///
/// Resolution costs `frames x streams` memory; that is the price of being
/// able to fingerprint a window without re-walking the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Frames in the program.
    pub frame_count: u64,
    /// Channel ids, in declaration (increasing) order.
    pub channels: Vec<i32>,
    /// `values[channel][frame]`, in Q units.
    pub values: Vec<Vec<i64>>,
}

impl Resolved {
    /// Validate and resolve. Refuses any program that breaks a declared rule.
    pub fn new(p: &MotionProgram) -> Result<Self, MotionError> {
        p.validate()?;
        let frame_count = p.frame_count;
        let channels: Vec<i32> = p.streams.iter().map(|s| s.channel).collect();
        let mut values: Vec<Vec<i64>> = p.streams.iter().map(|_| Vec::new()).collect();
        // validate() guarantees a key at frame 0 for every stream, so every
        // current value is set before the first frame is emitted.
        let mut current: Vec<i64> = vec![0; channels.len()];
        let mut keys = p.keys.iter();
        for f in 0..frame_count {
            while let Some(k) = keys.clone().next() {
                let k = *k;
                if k.frame != f {
                    break;
                }
                keys.next();
                if let Some(i) = channels.iter().position(|c| *c == k.channel) {
                    current[i] = k.value;
                }
            }
            for (v, c) in values.iter_mut().zip(current.iter()) {
                v.push(*c);
            }
        }
        Ok(Self {
            frame_count,
            channels,
            values,
        })
    }

    /// The half-open frame range `[lo, hi)` of window `index`.
    pub fn window_frames(&self, index: u64, window: u64) -> Result<(u64, u64), MotionError> {
        if window == 0 {
            return Err(MotionError::NotPositive);
        }
        let lo = index.checked_mul(window).ok_or(MotionError::Overflow)?;
        if lo >= self.frame_count {
            return Err(MotionError::FramePastEnd {
                frame: lo,
                frame_count: self.frame_count,
            });
        }
        let hi = lo
            .checked_add(window)
            .ok_or(MotionError::Overflow)?
            .min(self.frame_count);
        Ok((lo, hi))
    }

    /// `SHA-256` of one frame's state: the domain tag, the frame index, then
    /// every channel's value in channel order.
    pub fn frame_digest(&self, frame: u64) -> Result<Digest, MotionError> {
        if frame >= self.frame_count {
            return Err(MotionError::FramePastEnd {
                frame,
                frame_count: self.frame_count,
            });
        }
        let at = frame as usize;
        let mut h = Sha256::new();
        h.update(FRAME_DOMAIN);
        h.update(&frame.to_le_bytes());
        for v in &self.values {
            h.update(&v[at].to_le_bytes());
        }
        Ok(h.finalize())
    }

    /// `SHA-256` of one window's increment: the domain tag, the window index
    /// and length, the frame range, then every channel's value on every frame
    /// of the window.
    pub fn window_digest(&self, index: u64, window: u64) -> Result<Digest, MotionError> {
        let (lo, hi) = self.window_frames(index, window)?;
        let mut h = Sha256::new();
        h.update(WINDOW_DOMAIN);
        h.update(&index.to_le_bytes());
        h.update(&window.to_le_bytes());
        h.update(&lo.to_le_bytes());
        h.update(&hi.to_le_bytes());
        for f in lo..hi {
            let at = f as usize;
            for v in &self.values {
                h.update(&v[at].to_le_bytes());
            }
        }
        Ok(h.finalize())
    }

    /// Every window's increment digest, keyed by window index.
    pub fn windows(&self, window: u64) -> Result<BTreeMap<u64, Digest>, MotionError> {
        if window == 0 {
            return Err(MotionError::NotPositive);
        }
        let mut out = BTreeMap::new();
        let mut index = 0u64;
        while let Some(lo) = index.checked_mul(window) {
            if lo >= self.frame_count {
                break;
            }
            out.insert(index, self.window_digest(index, window)?);
            index += 1;
        }
        Ok(out)
    }

    /// The greatest absolute difference between two resolved programs, in Q
    /// units. Refuses programs with different frame counts or channels: those
    /// are not two readings of the same program.
    pub fn max_abs_deviation(a: &Resolved, b: &Resolved) -> Result<i128, MotionError> {
        if a.frame_count != b.frame_count || a.channels != b.channels {
            return Err(MotionError::NotComparable);
        }
        let mut worst = 0i128;
        for (va, vb) in a.values.iter().zip(b.values.iter()) {
            for (x, y) in va.iter().zip(vb.iter()) {
                let d = (*x as i128 - *y as i128).abs();
                if d > worst {
                    worst = d;
                }
            }
        }
        Ok(worst)
    }
}
