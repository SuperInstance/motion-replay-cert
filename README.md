# motion-replay-cert

Replay-agreement contracts for animation: a declared quantised motion-program
type, a float-to-declared-Q adapter with an outward-rounding enclosure, and an
agreement report that states the admissible clock-offset set instead of
claiming determinism.

`no_std` + `alloc`, `#![forbid(unsafe_code)]`, MSRV 1.70. Depends only on
`honest-core`, `tick-tape` and `actor-clocks`.

## The sentence not to misread

The output is **agreement within a clock-offset set and a declared band**. It
is not "deterministic animation", and no report this crate emits says so. When
two logs cannot be reconciled under the declared model, the answer is
`REFUSE-INCONSISTENT` — which is a result, not a failure of the tool.

## What it adds

**A declared quantised motion program.** `MotionProgram` is integers only:
per-stream fixed-point formats, absolute keys, one frame count, one canonical
byte encoding, one digest. The digest commits to the declared formats as well
as the values, because two readers can agree on every integer and disagree on
what the integers mean.

```rust
use motion_replay_cert::{quantize, Keyframe, MotionProgram, QFormat, Stream};

let q = QFormat::q16(); // declared: Q16 over ±32768.0

let program = MotionProgram {
    frame_count: 64,
    streams: vec![Stream { channel: 0, q }],
    keys: vec![
        Keyframe { frame: 0, channel: 0, value: 0 },
        Keyframe { frame: 32, channel: 0, value: 65_536 },
    ],
};
program.validate().unwrap();
let _digest = program.digest().unwrap();

// an engine's f64 reading arrives as an enclosure, never a bare point
let reading = quantize(0.1, &q).unwrap();
assert_eq!((reading.lo, reading.q, reading.hi), (6_553, 6_554, 6_554));
assert!(reading.width() <= 1);
```

**A float-to-declared-Q adapter with outward rounding.** `quantize` reads the
IEEE-754 bit pattern, recovers the exact dyadic rational, and does the rest in
`i128` — no float arithmetic anywhere in the crate's decision path. It returns
the exact floor and ceiling of `value * 2^frac_bits`, so the true value is
always inside the interval, and the error of the chosen integer is at most half
the declared band. The band comes from the format and never from the data.

A reading whose enclosure leaves the declared band is **refused, not clamped**:
clamping would move a value and leave the certificate describing something the
reader never saw.

**Increment fingerprints.** A window fingerprint hashes every channel's value
on every frame of the window, not just the boundary frame. A run that differs
inside a window and is back on the expected value by the next boundary is
invisible to boundary-only checkpoints and visible here.

**An agreement report.** The admissible clock-offset set is the exact feasible
set of an integer simple temporal network, solved by `actor-clocks`, not a
fitted parameter. The verdict is re-derived from the declarations and the
recorded values; a forged stored verdict does not survive `reverify`.

```rust
use motion_replay_cert::{experiment_readers, AgreementReport, EXPERIMENT_WINDOW, SEED};

let (readers, model) = experiment_readers(SEED).unwrap();
let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();

assert_eq!(report.verdict.code(), "ACCEPT");
assert_eq!(report.claim.code(), "bit-identical");
// a set of admissible offsets, never a single "the" offset
assert_eq!(report.offsets.len(), 2);
```

And the case the crate exists to get right:

```rust
use motion_replay_cert::{adversarial_readers, AgreementReport, EXPERIMENT_WINDOW, SEED};

let (readers, model) = adversarial_readers(SEED).unwrap();
let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();

// one observation pushed further than any declared offset can explain
assert_eq!(report.verdict.code(), "REFUSE-INCONSISTENT");
assert!(report.offsets.is_empty());
```

## The declared format rules

A program is valid, and can be encoded, hashed or replayed, only if all of
these hold. Each is refused with a typed error, never repaired:

| rule | refused with |
|---|---|
| `frame_count` in `1..=2^32`, at least one stream | `EmptyProgram` / `BadFormat` |
| streams strictly increasing by channel, `frac_bits <= 62`, `min <= max` | `UnsortedStreams` / `DuplicateChannel` / `BadFormat` |
| keys strictly increasing in `(frame, channel)` | `UnsortedKeys` |
| every stream carries a key at frame 0 | `MissingInitialKey` |
| every key names a declared channel, has `frame < frame_count`, and a value inside its band | `UnknownChannel` / `FramePastEnd` / `ValueOutOfBand` |

Between keys a channel holds its last value. That is a declared interpolation
rule, not an accident of the reader.

## The clock-offset model

Each reader's observation of an event is a **window**, never a point: a frame
reading carries a declared sampling uncertainty, so it enters the network as
`[frame - h, frame + h]`. Two readers' observations of the same event are tied
to one world time by a zero-width constraint; consecutive events in one log are
ordered by at least the declared gap. The reference clock has offset `[0, 0]`;
the other clock's offset is declared as a range and then solved.

Widening the declared uncertainty widens the admissible set, in exact integer
arithmetic:

| observation half width | admissible offset set |
|---|---|
| 1 frame | `[-7, -7]` |
| 2 frames | `[-9, -5]` |
| 3 frames | `[-11, -3]` |
| 4 frames | `[-13, -1]` |

## Verdicts

`AgreementReport` carries an `honest-core` `Verdict`, so a consumer that
already reads the family's verdicts needs no new parser.

| situation | verdict |
|---|---|
| an offset in the solved set explains both logs, and the programs agree within the declared band | `ACCEPT` |
| no offset explains both logs | `REFUSE-INCONSISTENT` |
| the programs differ and no bound was declared | `REFUSE-UNCERTIFIED-CLAIM` |
| the deviation exceeds the declared band | `REFUSE-BUDGET` |
| an input breaks a declared format rule | `REFUSE-MALFORMED` |

Motion-specific refusal kinds would be new `honest-core` variants, which is a
minor version bump of that crate. Until then the mapping above is this crate's
declared choice, not a claim that the existing vocabulary is a perfect fit.

## Not certified

Skinning, IK, retargeting, contact, physics, blending and post-processing are
outside this crate. It runs no simulation and makes no engine deterministic. A
BVH file is not a `MotionProgram`: a BVH reader feeds this type, it does not
replace it.

## Licence

MIT OR Apache-2.0.