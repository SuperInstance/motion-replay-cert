//! The agreement report, and the pre-registered kill test.

use honest_core::{ClockId, Refusal, Verdict};
use motion_replay_cert::synth::{EXPERIMENT_BREAK, EXPERIMENT_OFFSET, EXPERIMENT_WINDOW};
use motion_replay_cert::{
    admissible_offsets, adversarial_readers, experiment_readers, AgreementReport, ClaimClass,
    MotionError, OffsetModel, SEED,
};

#[test]
fn the_consistent_pair_is_accepted_with_an_admissible_offset_set() {
    let (readers, model) = experiment_readers(SEED).unwrap();
    let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();

    assert_eq!(report.verdict, Verdict::Accept);
    assert_eq!(report.claim, ClaimClass::BitIdentical);
    assert_eq!(report.first_divergent_window, None);
    assert_eq!(report.first_divergent_frame, None);
    assert_eq!(report.offsets.len(), 2);

    // the first clock is the reference
    assert_eq!((report.offsets[0].lo, report.offsets[0].hi), (0, 0));

    // the solved set for the second clock contains the offset the log was
    // generated with: world = local + offset, so the generating offset is
    // -EXPERIMENT_OFFSET
    let o = report.offsets[1];
    assert!(
        o.lo <= -EXPERIMENT_OFFSET && -EXPERIMENT_OFFSET <= o.hi,
        "admissible set [{}, {}] excludes the generating offset {}",
        o.lo,
        o.hi,
        -EXPERIMENT_OFFSET
    );
}

#[test]
fn the_answer_is_a_set_and_never_a_claim_of_determinism() {
    let (readers, model) = experiment_readers(SEED).unwrap();
    let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
    let o = report.offsets[1];
    assert!(o.lo <= o.hi);
    let json = report.to_json().unwrap();
    assert!(
        !json.contains("deterministic"),
        "the report must not claim determinism"
    );
    assert!(json.contains("\"verdict\":\"ACCEPT\""));
}

#[test]
fn the_adversarial_pair_is_refused_inconsistent() {
    let (readers, model) = adversarial_readers(SEED).unwrap();
    let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
    assert_eq!(report.verdict.code(), "REFUSE-INCONSISTENT");
    assert_eq!(report.verdict, Verdict::refuse(Refusal::Inconsistent));
    assert!(report.offsets.is_empty());
}

#[test]
fn every_pushed_observation_is_refused_inconsistent() {
    let (base, model) = experiment_readers(SEED).unwrap();
    let n = base[1].log.events.len();
    assert!(n > 2, "the sweep needs more than two events");
    for idx in 0..n {
        let mut readers = base.clone();
        readers[1].log.events[idx].frame += EXPERIMENT_BREAK;
        let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
        assert_eq!(
            report.verdict.code(),
            "REFUSE-INCONSISTENT",
            "pushing event {idx} was not caught"
        );
    }
}

#[test]
fn a_forged_stored_verdict_does_not_survive_reverification() {
    let (readers, model) = adversarial_readers(SEED).unwrap();
    let mut report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
    assert_eq!(report.verdict.code(), "REFUSE-INCONSISTENT");

    report.verdict = Verdict::Accept;
    report.claim = ClaimClass::BitIdentical;
    assert_eq!(report.reverify().unwrap().code(), "REFUSE-INCONSISTENT");
    assert_eq!(
        report.recompute().unwrap().verdict,
        Verdict::refuse(Refusal::Inconsistent)
    );
}

#[test]
fn bounded_agreement_needs_a_declared_bound() {
    let (mut readers, model) = experiment_readers(SEED).unwrap();
    readers[1].program.keys[0].value += 1;

    let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
    assert_eq!(report.verdict, Verdict::refuse(Refusal::UncertifiedClaim));
    assert_eq!(report.claim, ClaimClass::BoundedAgreement { max_abs: 1 });
    assert!(report.first_divergent_window.is_some());
    assert_eq!(report.first_divergent_frame, Some(0));
}

#[test]
fn the_same_deviation_is_admitted_or_refused_by_the_declared_bound() {
    let (mut readers, model) = experiment_readers(SEED).unwrap();
    readers[1].program.keys[0].value += 1;

    let loose = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, Some(1)).unwrap();
    assert_eq!(loose.verdict, Verdict::Accept);
    assert_eq!(loose.claim, ClaimClass::BoundedAgreement { max_abs: 1 });

    let tight = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, Some(0)).unwrap();
    assert_eq!(tight.verdict.code(), "REFUSE-BUDGET");
    assert!(!tight.verdict.accepted());
    assert_eq!(tight.max_abs_deviation, 1);
}

#[test]
fn malformed_inputs_are_refused_before_any_agreement() {
    let (readers, model) = experiment_readers(SEED).unwrap();

    assert_eq!(
        AgreementReport::issue(&readers[..1], &model, EXPERIMENT_WINDOW, None).unwrap_err(),
        MotionError::ReaderCount(1)
    );
    assert_eq!(
        AgreementReport::issue(&readers, &model, 0, None).unwrap_err(),
        MotionError::NotPositive
    );

    let mut same_clock = readers.clone();
    same_clock[1].log.clock = ClockId(0);
    assert_eq!(
        admissible_offsets(&same_clock[0].log, &same_clock[1].log, &model).unwrap_err(),
        MotionError::BadLog
    );

    let mut missing = readers.clone();
    missing[1].log.events.pop();
    assert_eq!(
        admissible_offsets(&missing[0].log, &missing[1].log, &model).unwrap_err(),
        MotionError::NotComparable
    );

    let mut unordered = readers.clone();
    unordered[0].log.events.swap(0, 1);
    assert_eq!(
        admissible_offsets(&unordered[0].log, &unordered[1].log, &model).unwrap_err(),
        MotionError::BadLog
    );
}

#[test]
fn an_observation_is_never_a_point() {
    assert!(OffsetModel::new(-16, 16, 1, 1).is_ok());
    assert_eq!(
        OffsetModel::new(16, -16, 1, 1).unwrap_err(),
        MotionError::BadFormat
    );
    assert_eq!(
        OffsetModel::new(-16, 16, 0, 1).unwrap_err(),
        MotionError::NotPositive
    );
    assert_eq!(
        OffsetModel::new(-16, 16, 1, 0).unwrap_err(),
        MotionError::NotPositive
    );
}

#[test]
fn the_admissible_set_widens_with_the_declared_uncertainty() {
    let (readers, _) = experiment_readers(SEED).unwrap();
    let mut last: Option<(i64, i64)> = None;
    for h in [1_i64, 2, 3, 4] {
        let model = OffsetModel::new(-16, 16, h, 1).unwrap();
        let s = admissible_offsets(&readers[0].log, &readers[1].log, &model).unwrap();
        println!(
            "half_width={h} verdict={} offsets={:?}",
            s.verdict.code(),
            s.offsets
                .iter()
                .map(|o| (o.clock.0, o.lo, o.hi))
                .collect::<Vec<_>>()
        );
        assert!(
            s.verdict.accepted(),
            "half width {h} should stay consistent"
        );
        let o = s.offsets[1];
        assert!(
            o.lo <= -EXPERIMENT_OFFSET && -EXPERIMENT_OFFSET <= o.hi,
            "half width {h}: set [{}, {}] excludes the generating offset",
            o.lo,
            o.hi
        );
        if let Some((plo, phi)) = last {
            assert!(
                o.lo <= plo && phi <= o.hi,
                "the admissible set shrank at half width {h}"
            );
        }
        last = Some((o.lo, o.hi));
    }
}

#[test]
fn the_seeded_experiment_is_reproducible() {
    let (a, _) = experiment_readers(SEED).unwrap();
    let (b, _) = experiment_readers(SEED).unwrap();
    assert_eq!(a, b);
    let (c, _) = experiment_readers(SEED.wrapping_add(1)).unwrap();
    assert_ne!(a[0].program, c[0].program);
}
