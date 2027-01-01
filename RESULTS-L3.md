# RESULTS-L3 — `motion-replay-cert`

Lane L3. Crate at `breakthroughs/rnd/motion-replay-cert/`. The lane working
tree had `publish = false` and no git remote touched. The crate was
subsequently root-gated and published as **0.1.0** on crates.io. This
packaging patch is **0.1.1**: it ships `LICENSE-MIT` and `LICENSE-APACHE`
and leaves the manifest license field `MIT OR Apache-2.0` unchanged. No
behavior changed.

Labels: `[proved]` read in a cited file · `[measured]` observed by a command
this session · `[design]` our choice · `[inferred]` reasoned, not executed.

## 1. Reused vs built

**Reused, by published version, no path dependencies** `[measured]`
`cargo build` resolved `honest-core 0.1.1`, `tick-tape 0.1.1`,
`actor-clocks 0.1.1` from crates.io. All three declare `rust-version = "1.70"`,
so no dependency forces the MSRV above 1.70.

| estate mechanism | how this crate uses it |
|---|---|
| `tick-tape::Tape` + `World` | `ProgramWorld` is a motion program as a tape world; frame 0 is the tape's initial state, frame `f >= 1` is scheduled on tick `f - 1`, so a checkpoint at tick `t` hashes exactly frame `t` |
| `tick-tape::compare` | `first_divergence` delegates to it; the algorithmic pattern is the estate's, not a second implementation |
| `tick-tape::log_chain` | `log_chain_for` turns a checkpoint log into one `honest-core` chain |
| `honest-core::Sha256`, `Digest` | program digest, frame digests, window fingerprints |
| `honest-core::Chain` / `Verifier` | a whole run is vouched for by one anchor (test: `a_whole_run_is_vouched_for_by_one_anchor`) |
| `honest-core::Verdict` / `Refusal` | the report's verdict and the closed refusal vocabulary |
| `honest-core::Cert` / `Value` | the declared band as an exact rational; the over-band certificate |
| `honest-core::Provenance` | event logs are labelled (`SIMULATED` for the synthetic experiment) |
| `actor-clocks::Network` | the admissible clock-offset set, solved exactly |

**Built new** `[design]`

1. `MotionProgram` v0 — declared quantised program type, canonical bytes,
   digest, validation rules.
2. `quantize` — the float-to-declared-Q adapter with outward rounding.
3. `Resolved` window fingerprints — increment digests over a whole window.
4. `AgreementReport` — the animation-domain report: which increment first
   diverged, under which clock-offset model, with the admissible offset set.
5. `synth` — seeded, `SIMULATED` experiment fixtures, including the
   pre-registered adversarial pair.
6. `json` — a deterministic integer-only JSON writer, so goldens are a pure
   function of the report.

`interval-core` is published at 0.1.1 and could host the enclosure arithmetic;
it is **not** a dependency here. The adapter's exact `i128` floor/ceil is
small enough to state directly, and the crate keeps three dependencies.

## 2. Property-test counts `[measured]`

`cargo test --test quantize_property -- --nocapture`:

```
samples=100000 in_band=39522 refused=49392 oracle_out_of_range=11072 violations=0
```

- **100,000** seeded readings from a fixed SplitMix64 seed
  (`0x0123_4567_89AB_CDEF`), drawn from four shapes: raw bit patterns, exact
  Q16 grid values, integers, and arbitrary exponents.
- **39,522** accepted. Each was checked for: exact tightness (the returned
  enclosure equals the oracle's exact floor/ceil), containment of the true
  rational, `q` inside `[lo, hi]`, width `<= 1`, error within half the declared
  band, and band equal to the format's declared epsilon.
- **49,392** refused as out of band; the oracle agreed each was genuinely
  outside the declared band.
- **11,072** past the oracle's own range; each was required to be refused.
- **0** violations.
- The remaining **14** readings were non-finite (NaN or infinity from raw bit
  patterns) and are covered by a separate refusal test.

The oracle in `tests/quantize_property.rs::oracle` is written from scratch and
shares no code with the crate: it recovers the exact dyadic rational from the
bit pattern and decides containment, tightness and the band by its own integer
reasoning, with its own overflow handling.

**Not swept:** `f32` inputs (the adapter takes `f64` only, by design), and
formats other than Q16 in the 100k sweep — Q formats from 0 to 62 fraction bits
are covered by a smaller table test.

## 3. The REFUSE-INCONSISTENT evidence `[measured]`

The pre-registered kill test: for truly inconsistent logs the tool must answer
`REFUSE-INCONSISTENT`.

- `the_adversarial_pair_is_refused_inconsistent` — one observation pushed 40
  frames, beyond what any declared offset plus observation window can explain.
  Verdict `REFUSE-INCONSISTENT`, admissible set empty.
- `every_pushed_observation_is_refused_inconsistent` — the same push applied to
  **each** of the 21 events in turn. All 21 refused.
- `a_forged_stored_verdict_does_not_survive_reverification` — a report whose
  stored verdict is overwritten with `Accept` and whose claim is overwritten
  with `bit-identical` still re-derives `REFUSE-INCONSISTENT` through
  `reverify` and `recompute`.
- `the_admissible_set_widens_with_the_declared_uncertainty` — the positive
  control. The same two logs under increasing declared observation uncertainty
  give `[-7,-7]`, `[-9,-5]`, `[-11,-3]`, `[-13,-1]`, each containing the offset
  the log was generated with, and each wider than the last by exactly 2 per
  unit of half width. The claim is a set, and the set is exact.

The consistent pair is accepted as `bit-identical` with the offset set above.

## 4. Gates `[measured]`

`.research-cache/templates/ci-features.sh` against the crate, clippy on the
house 1.101.0 pin, MSRV 1.70 with `Cargo.lock` moved aside and restored:

```text
crate:    motion-replay-cert
features: std
msrv:     1.70
clippy:   1.101.0
PASS  cargo fmt --check
PASS  cargo test (default features)
PASS  cargo test --release (default features)
PASS  cargo test --features std
PASS  cargo test --all-features
PASS  cargo test --no-default-features
PASS  cargo clippy --all-targets -- -D warnings
PASS  cargo clippy --features std --all-targets -- -D warnings
PASS  cargo clippy --all-features --all-targets -- -D warnings
PASS  cargo clippy --no-default-features --all-targets -- -D warnings
PASS  cargo doc --no-deps (-D warnings)
PASS  cargo +1.70 test (MSRV)
ALL GATES PASSED (motion-replay-cert)
```

36 tests across five integration suites, plus 4 doctests (1 in `lib.rs`, 3
from the README, which is compiled as doctests). `#![forbid(unsafe_code)]`
crate-wide; `#![deny(clippy::float_arithmetic)]` crate-wide, with no
`allow` anywhere — the adapter touches `f64` only to read its bit pattern.

## 5. Honest limitations

- **The refusal vocabulary is borrowed, not extended.** Motion-specific kinds
  (`UndeclaredFormat`, `PoseSpaceUncertified`) would be new `honest-core`
  variants, which is a minor bump of a crate this lane does not own. The
  mapping used instead is declared in the README: `REFUSE-INCONSISTENT` for an
  infeasible offset model, `REFUSE-UNCERTIFIED-CLAIM` for a bounded-agreement
  claim with no bound, `REFUSE-BUDGET` for a deviation over the declared band,
  `REFUSE-MALFORMED` for a format violation, `REFUSE-INFEASIBLE` for arithmetic
  that leaves the representable range. `REFUSE-BUDGET` is the weakest fit and
  is flagged as such.
- **No JSON reader.** The report renders deterministically and goldens are
  pinned, but a serialised report is not re-parsed, so re-derivation happens on
  the in-memory report. A reader would be needed before a report can travel
  over a wire and be verified by a third party.
- **The agreement is about event timing and program content, not about
  rendering.** A report says two readers' programs agree within a band and
  their logs are reconcilable under a declared offset set. It says nothing
  about the images either produced.
- **The synthetic experiment is `SIMULATED`.** It demonstrates the machinery on
  seeded jitter, not on two real engines. The scout-a falsifier was "two
  independently recorded engine logs"; that needs real logs and is not done
  here.
- **`Resolved` costs `frames x streams` memory.** Acceptable for v0 and for
  the experiment's 240 frames; a streaming window fingerprint would be needed
  for long clips.
- **Absolute keys only.** v0 declares absolute keyframe values; delta keys are
  not offered, because a canonical encoding with both would need a declared
  rule for which one a program uses.

## 6. Open questions

**For L1 (`bvh-canon`, the BVH feeder)**

1. What is the declared mapping from a BVH channel to a `MotionProgram`
   stream? `MotionProgram` needs a channel id and a declared Q format per
   stream; BVH has joint names, channel names and float values. Who declares
   the Q format — the canonicaliser, or the corpus manifest?
2. Is step-hold the right declared interpolation between keys? v0 declares it.
   BVH is sampled per frame, so a BVH feeder may simply emit one key per frame
   and never exercise the rule — but if it decimates, the interpolation rule
   becomes a real decision.
3. Do BVH rotations arrive as Euler triples or quaternions? `MotionProgram`
   stores whatever integers the feeder declares; it has no notion of a
   rotation, and a quaternion needs a declared normalisation rule before it can
   be an exact integer stream.

**For L4 (`tminus-motion`)**

1. The admissible offset set is an interval per clock, from an exact STN. Can
   a T-minus event carry a *set*? Scout-a's finding is that the dispatcher's
   500 ms float beat cannot express a frame-accurate cue at all; if L4 wants
   this crate's offset model, the event schema needs an integer tick base and
   a declared offset range, not a wall-clock delay.
2. Degraded mode (a late arrival interpolating inside the last certified band)
   needs a band to interpolate inside. This crate can supply the band as data
   (`OffsetModel`, `band`) but defines no interpolation; that is L2's
   `pose-band-cert` question, not this one's.
3. If a cue must be refused, which code? This crate's verdict vocabulary is
   `honest-core`'s. A T-minus consumer should read the same codes rather than
   invent a second set.

## 7. Not done

- Lane working tree: `publish = false`, no git remote touched. Subsequently
  root-gated and published as 0.1.0 on crates.io. Packaging patch 0.1.1
  ships the license texts; this lane does not publish 0.1.1.
- Published `Cargo.toml` carries `repository`, `homepage`, and
  `documentation`. The lane working tree omitted them because the repo did
  not exist yet.
- No CI workflow file; the house gate script was run directly.
- Packaging patch 0.1.1 vendors `LICENSE-MIT` and `LICENSE-APACHE`. The
  published 0.1.0 tarball declared `MIT OR Apache-2.0` and shipped no
  license text.