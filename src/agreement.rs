//! The agreement report: what this crate will and will not claim.
//!
//! The claim is never "deterministic animation". It is: *there exists a clock
//! offset inside the reported set that explains both event logs, and the
//! recorded values agree within the declared band*. The offset set is not a
//! fitted parameter; it is the exact feasible set of an integer simple
//! temporal network solved by `actor-clocks`.
//!
//! The model is deliberately small. Each reader's observation of an event is
//! a **window**, never a point: a frame reading has a declared sampling
//! uncertainty, so it enters the network as `[frame - h, frame + h]`. Two
//! readers' observations of the *same* event are tied to the same world time
//! by a zero-width constraint, and consecutive events in one log are ordered
//! by at least the declared gap. The reference clock has offset `[0, 0]`; the
//! other clock's offset is declared as a range and then *solved*.
//!
//! When no offset explains both logs, the answer is `REFUSE-INCONSISTENT`.
//! That is the honest outcome, not a failure of the tool: it means the two
//! logs cannot be two readings of one program under the declared model.

use actor_clocks::{Anchor, ClockSpec, Constraint, Network, OffsetRange};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use honest_core::{Cert, ClockId, Digest, Provenance, Refusal, Value, Verdict};

use crate::error::MotionError;
use crate::json::Json;
use crate::program::MotionProgram;
use crate::replay::compare_programs;

/// The report's schema tag.
pub const REPORT_SCHEMA: &str = "motion-replay-cert/agreement/v0";

/// The predicates every issued report ran, in order.
pub const CHECKED: [&str; 5] = [
    "program-canonical-bytes",
    "program-digest",
    "stn-offset-feasibility",
    "window-fingerprints",
    "max-abs-deviation",
];

/// The declared clock-offset model. All values are frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OffsetModel {
    /// Least declared offset of the second clock relative to world time.
    pub declared_lo: i64,
    /// Greatest declared offset of the second clock relative to world time.
    pub declared_hi: i64,
    /// Half width of one observation's window. Must be at least 1: an
    /// observation is never a point.
    pub observation_half_width: i64,
    /// Least world-time gap between consecutive events of one log.
    pub min_event_gap: i64,
}

impl OffsetModel {
    /// Declare a model. Refuses an inverted offset range and non-positive
    /// widths and gaps.
    pub const fn new(
        declared_lo: i64,
        declared_hi: i64,
        observation_half_width: i64,
        min_event_gap: i64,
    ) -> Result<Self, MotionError> {
        if declared_hi < declared_lo {
            return Err(MotionError::BadFormat);
        }
        if observation_half_width < 1 || min_event_gap < 1 {
            return Err(MotionError::NotPositive);
        }
        Ok(Self {
            declared_lo,
            declared_hi,
            observation_half_width,
            min_event_gap,
        })
    }
}

/// One logged observation: which event, and the local frame it was seen on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoggedEvent {
    /// The event id, shared across readers.
    pub event: u32,
    /// The frame the reader saw it on, in that reader's own clock.
    pub frame: i64,
}

/// One reader's event log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventLog {
    /// The clock the frames are on.
    pub clock: ClockId,
    /// Where the log came from. Never empty.
    pub source: String,
    /// What kind of source it is.
    pub provenance: Provenance,
    /// The observations, strictly increasing by event id.
    pub events: Vec<LoggedEvent>,
}

impl EventLog {
    fn validate(&self) -> Result<(), MotionError> {
        if self.events.is_empty() || self.source.is_empty() {
            return Err(MotionError::BadLog);
        }
        for w in self.events.windows(2) {
            if w[0].event >= w[1].event {
                return Err(MotionError::BadLog);
            }
        }
        Ok(())
    }
}

/// One reader: the program it ran and the log it kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reader {
    /// The reader's name, for the report.
    pub name: String,
    /// The program this reader recorded.
    pub program: MotionProgram,
    /// The event log this reader kept.
    pub log: EventLog,
}

/// What the temporal network said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OffsetSolution {
    /// `ACCEPT`, or `REFUSE-INCONSISTENT` when no offset explains both logs.
    pub verdict: Verdict,
    /// Per clock, the exact set of offsets that keeps the declarations
    /// consistent. Empty when inconsistent.
    pub offsets: Vec<OffsetRange>,
}

/// The claim class an agreement is stated in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClaimClass {
    /// The two programs' canonical bytes are identical.
    BitIdentical,
    /// The two programs differ, and by at most this much in Q units.
    BoundedAgreement {
        /// The greatest absolute deviation observed, in Q units.
        max_abs: i128,
    },
}

impl ClaimClass {
    /// The stable wire code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::BitIdentical => "bit-identical",
            Self::BoundedAgreement { .. } => "bounded-agreement",
        }
    }
}

/// Solve the admissible clock-offset set for two event logs.
///
/// The first log's clock is the reference (`[0, 0]`); the second clock's
/// offset is declared by `model` and then solved.
pub fn admissible_offsets(
    a: &EventLog,
    b: &EventLog,
    model: &OffsetModel,
) -> Result<OffsetSolution, MotionError> {
    a.validate()?;
    b.validate()?;
    if a.clock == b.clock {
        return Err(MotionError::BadLog);
    }
    let ids_a: Vec<u32> = a.events.iter().map(|e| e.event).collect();
    let ids_b: Vec<u32> = b.events.iter().map(|e| e.event).collect();
    if ids_a != ids_b {
        return Err(MotionError::NotComparable);
    }

    let h = model.observation_half_width;
    let clocks = vec![
        ClockSpec::reference(a.clock),
        ClockSpec::new(b.clock, model.declared_lo, model.declared_hi)
            .map_err(|_| MotionError::BadFormat)?,
    ];

    let mut anchors = Vec::with_capacity(2 * a.events.len());
    for (log, prefix) in [(a, "a"), (b, "b")] {
        for e in &log.events {
            let lo = e.frame.checked_sub(h).ok_or(MotionError::Overflow)?;
            let hi = e.frame.checked_add(h).ok_or(MotionError::Overflow)?;
            let anchor = Anchor::new(
                &format!("{prefix}/{}", e.event),
                log.clock,
                lo,
                hi,
                &log.source,
            )
            .map_err(|_| MotionError::BadLog)?
            .with_provenance(log.provenance);
            anchors.push(anchor);
        }
    }

    let mut constraints = Vec::new();
    for (log, prefix) in [(a, "a"), (b, "b")] {
        for w in log.events.windows(2) {
            let c = Constraint::new(
                &format!("{prefix}/order/{}", w[0].event),
                &format!("{prefix}/{}", w[0].event),
                &format!("{prefix}/{}", w[1].event),
                model.min_event_gap,
                &log.source,
            )
            .map_err(|_| MotionError::BadLog)?;
            constraints.push(c);
        }
    }
    for e in &a.events {
        // the same event, seen twice, is one world time
        let c = Constraint::new(
            &format!("same/{}", e.event),
            &format!("a/{}", e.event),
            &format!("b/{}", e.event),
            0,
            &a.source,
        )
        .map_err(|_| MotionError::BadLog)?
        .max_gap(0)
        .map_err(|_| MotionError::BadLog)?;
        constraints.push(c);
    }

    let net = Network::new(clocks, anchors, constraints).map_err(|_| MotionError::BadLog)?;
    let check = net.check();
    Ok(OffsetSolution {
        verdict: check.verdict(),
        offsets: check.offsets,
    })
}

/// The verdict and the numbers behind it, recomputed from the declarations.
struct Derived {
    verdict: Verdict,
    offsets: Vec<OffsetRange>,
    first_divergent_window: Option<u64>,
    first_divergent_frame: Option<u64>,
    compared_windows: u64,
    max_abs_deviation: i128,
    claim: ClaimClass,
}

fn derive(
    readers: &[Reader],
    model: &OffsetModel,
    tick_window: u64,
    band: Option<i64>,
) -> Result<Derived, MotionError> {
    if readers.len() != 2 {
        return Err(MotionError::ReaderCount(readers.len()));
    }
    if tick_window == 0 {
        return Err(MotionError::NotPositive);
    }
    let solution = admissible_offsets(&readers[0].log, &readers[1].log, model)?;
    let same_program = readers[0].program.digest()? == readers[1].program.digest()?;
    let comparison = compare_programs(&readers[0].program, &readers[1].program, tick_window)?;

    let claim = if same_program {
        ClaimClass::BitIdentical
    } else {
        ClaimClass::BoundedAgreement {
            max_abs: comparison.max_abs_deviation,
        }
    };
    let content_verdict = if same_program {
        Verdict::Accept
    } else {
        match band {
            // a bounded-agreement claim with no declared bound rests on
            // nothing: refuse rather than emit a number
            None => Verdict::refuse(Refusal::UncertifiedClaim),
            Some(b) => {
                if comparison.max_abs_deviation <= b as i128 {
                    Verdict::Accept
                } else {
                    Verdict::refuse_with(
                        Refusal::Budget,
                        Cert::new(
                            "motion-replay-cert/max-abs-deviation",
                            "declared-q-units",
                            Value::int(b),
                        ),
                    )
                }
            }
        }
    };

    let verdict = if solution.verdict.accepted() {
        content_verdict
    } else {
        solution.verdict
    };
    let first_divergent_window = if same_program {
        None
    } else {
        comparison.divergence.first
    };
    let first_divergent_frame = if same_program {
        None
    } else {
        comparison.first_divergent_frame
    };

    Ok(Derived {
        verdict,
        offsets: solution.offsets,
        first_divergent_window,
        first_divergent_frame,
        compared_windows: comparison.divergence.compared,
        max_abs_deviation: comparison.max_abs_deviation,
        claim,
    })
}

/// An agreement report: which increment first diverged, under which
/// clock-offset model, and what may be claimed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgreementReport {
    /// The schema tag.
    pub schema: &'static str,
    /// The first reader's program digest.
    pub program_digest: Digest,
    /// The fingerprint window, in frames.
    pub tick_window: u64,
    /// The declared clock-offset model.
    pub model: OffsetModel,
    /// The declared band for a bounded-agreement claim, in Q units.
    pub band: Option<i64>,
    /// The two readers, in declaration order.
    pub readers: Vec<Reader>,
    /// The admissible offset set, empty when inconsistent.
    pub offsets: Vec<OffsetRange>,
    /// The first window whose increment digests differ.
    pub first_divergent_window: Option<u64>,
    /// The first frame of that window.
    pub first_divergent_frame: Option<u64>,
    /// How many windows were compared.
    pub compared_windows: u64,
    /// The greatest absolute deviation over the program, in Q units.
    pub max_abs_deviation: i128,
    /// The claim class.
    pub claim: ClaimClass,
    /// The derived verdict. Never trusted: `reverify` recomputes it.
    pub verdict: Verdict,
    /// The predicates that were run.
    pub checked: Vec<&'static str>,
}

impl AgreementReport {
    /// Issue a report. The verdict is derived here from the declarations and
    /// the recorded values; nothing is copied in from the caller.
    pub fn issue(
        readers: &[Reader],
        model: &OffsetModel,
        tick_window: u64,
        band: Option<i64>,
    ) -> Result<Self, MotionError> {
        if readers.len() != 2 {
            return Err(MotionError::ReaderCount(readers.len()));
        }
        let d = derive(readers, model, tick_window, band)?;
        let program_digest = readers[0].program.digest()?;
        Ok(Self {
            schema: REPORT_SCHEMA,
            program_digest,
            tick_window,
            model: *model,
            band,
            readers: readers.to_vec(),
            offsets: d.offsets,
            first_divergent_window: d.first_divergent_window,
            first_divergent_frame: d.first_divergent_frame,
            compared_windows: d.compared_windows,
            max_abs_deviation: d.max_abs_deviation,
            claim: d.claim,
            verdict: d.verdict,
            checked: CHECKED.to_vec(),
        })
    }

    /// Recompute the whole report from the declarations and the recorded
    /// values inside it, ignoring every derived field.
    pub fn recompute(&self) -> Result<Self, MotionError> {
        Self::issue(&self.readers, &self.model, self.tick_window, self.band)
    }

    /// Recompute and return only the verdict. A forged stored verdict does
    /// not survive this.
    pub fn reverify(&self) -> Result<Verdict, MotionError> {
        Ok(self.recompute()?.verdict)
    }

    /// The report as a deterministic JSON value: fixed key order, integers
    /// only, no floats.
    ///
    /// Fallible on purpose: a reader's program digest is recomputed here, and
    /// a report whose programs no longer validate renders no JSON rather than
    /// a zero digest.
    pub fn json(&self) -> Result<Json, MotionError> {
        let mut reader_json = Vec::with_capacity(self.readers.len());
        for r in &self.readers {
            let digest = r.program.digest()?;
            reader_json.push(Json::object(vec![
                ("name", Json::Str(r.name.clone())),
                ("program_digest", Json::Str(hex_string(&digest))),
                ("clock", Json::Int(i128::from(r.log.clock.0))),
                ("source", Json::Str(r.log.source.clone())),
                (
                    "provenance",
                    Json::Str(String::from(r.log.provenance.code())),
                ),
                (
                    "events",
                    Json::Array(
                        r.log
                            .events
                            .iter()
                            .map(|e| {
                                Json::object(vec![
                                    ("event", Json::Int(i128::from(e.event))),
                                    ("frame", Json::Int(i128::from(e.frame))),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]));
        }
        let readers = reader_json;
        let offsets = self
            .offsets
            .iter()
            .map(|o| {
                Json::object(vec![
                    ("clock", Json::Int(i128::from(o.clock.0))),
                    ("lo", Json::Int(i128::from(o.lo))),
                    ("hi", Json::Int(i128::from(o.hi))),
                    ("full", Json::Bool(o.full)),
                ])
            })
            .collect();
        let optional = |v: Option<u64>| match v {
            Some(x) => Json::Int(i128::from(x)),
            None => Json::Null,
        };
        Ok(Json::object(vec![
            ("schema", Json::Str(String::from(self.schema))),
            (
                "program_digest",
                Json::Str(hex_string(&self.program_digest)),
            ),
            ("tick_window", Json::Int(i128::from(self.tick_window))),
            (
                "model",
                Json::object(vec![
                    ("declared_lo", Json::Int(i128::from(self.model.declared_lo))),
                    ("declared_hi", Json::Int(i128::from(self.model.declared_hi))),
                    (
                        "observation_half_width",
                        Json::Int(i128::from(self.model.observation_half_width)),
                    ),
                    (
                        "min_event_gap",
                        Json::Int(i128::from(self.model.min_event_gap)),
                    ),
                ]),
            ),
            (
                "band",
                match self.band {
                    Some(b) => Json::Int(i128::from(b)),
                    None => Json::Null,
                },
            ),
            ("readers", Json::Array(readers)),
            ("offsets", Json::Array(offsets)),
            (
                "first_divergent_window",
                optional(self.first_divergent_window),
            ),
            (
                "first_divergent_frame",
                optional(self.first_divergent_frame),
            ),
            (
                "compared_windows",
                Json::Int(i128::from(self.compared_windows)),
            ),
            ("max_abs_deviation", Json::Int(self.max_abs_deviation)),
            ("claim", Json::Str(String::from(self.claim.code()))),
            ("verdict", Json::Str(String::from(self.verdict.code()))),
            (
                "checked",
                Json::Array(
                    self.checked
                        .iter()
                        .map(|c| Json::Str(String::from(*c)))
                        .collect(),
                ),
            ),
        ]))
    }

    /// The report rendered as JSON text.
    pub fn to_json(&self) -> Result<String, MotionError> {
        Ok(self.json()?.render())
    }
}

/// Lower-case hex of a digest.
fn hex_string(d: &Digest) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for b in d.iter() {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}
