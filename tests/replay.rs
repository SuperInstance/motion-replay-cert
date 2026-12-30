//! Replay over a motion program, on `tick-tape`'s tape and comparison.

use std::collections::BTreeMap;

use honest_core::{Outcome, Verifier};
use motion_replay_cert::{
    checkpoint_log, compare_programs, first_divergence, log_chain_for, Keyframe, MotionProgram,
    QFormat, Resolved, Stream, LOG_DOMAIN,
};

fn q() -> QFormat {
    QFormat::q16()
}

fn flat() -> MotionProgram {
    MotionProgram {
        frame_count: 40,
        streams: vec![Stream { channel: 0, q: q() }],
        keys: vec![Keyframe {
            frame: 0,
            channel: 0,
            value: 0,
        }],
    }
}

#[test]
fn a_tape_checkpoint_is_a_frame_digest() {
    let p = flat();
    let log = checkpoint_log(&p, 8).unwrap();
    let r = Resolved::new(&p).unwrap();
    for (tick, digest) in &log {
        assert_eq!(
            *digest,
            r.frame_digest(*tick).unwrap(),
            "checkpoint at tick {tick} is not the frame digest"
        );
    }
    let ticks: Vec<u64> = log.keys().copied().collect();
    assert_eq!(ticks, vec![0, 8, 16, 24, 32]);
}

#[test]
fn a_whole_run_is_vouched_for_by_one_anchor() {
    let p = flat();
    let log = checkpoint_log(&p, 8).unwrap();
    let chain = log_chain_for(&log, LOG_DOMAIN);
    let anchor = chain.anchor();
    assert_eq!(chain.records(), log.len() as u64);

    let mut v = Verifier::new(LOG_DOMAIN, b"", Some(&anchor)).unwrap();
    for (t, h) in &log {
        let mut row = [0u8; 40];
        row[..8].copy_from_slice(&t.to_le_bytes());
        row[8..].copy_from_slice(h);
        v.push(&row, None, true).unwrap();
    }
    assert_eq!(
        v.finish(),
        Ok(Outcome::Anchored {
            records: log.len() as u64
        })
    );
}

#[test]
fn a_window_fingerprint_catches_what_boundary_checkpoints_cannot() {
    // a blip on frames 20 and 21 that is back to zero by frame 22
    let mut blip = flat();
    blip.keys.push(Keyframe {
        frame: 20,
        channel: 0,
        value: 1000,
    });
    blip.keys.push(Keyframe {
        frame: 22,
        channel: 0,
        value: 0,
    });
    blip.validate().unwrap();

    // boundary states at 0, 8, 16, 24 and 32 are all zero in both runs, so a
    // boundary-only checkpoint log reports the two runs identical
    let ca = checkpoint_log(&flat(), 8).unwrap();
    let cb = checkpoint_log(&blip, 8).unwrap();
    assert!(
        first_divergence(&ca, &cb).identical,
        "boundary checkpoints were expected to miss this"
    );

    // the increment fingerprint sees it, and says which window
    let cmp = compare_programs(&flat(), &blip, 8).unwrap();
    assert_eq!(cmp.divergence.first, Some(2));
    assert_eq!(cmp.first_divergent_frame, Some(16));
    assert_eq!(cmp.max_abs_deviation, 1000);
    assert!(!cmp.divergence.identical);
}

#[test]
fn divergence_names_the_first_differing_window() {
    let mut base = flat();
    base.keys.push(Keyframe {
        frame: 10,
        channel: 0,
        value: 500,
    });
    let mut other = base.clone();
    other.keys[1].value += 1;

    let cmp = compare_programs(&base, &other, 8).unwrap();
    assert_eq!(cmp.divergence.first, Some(1));
    assert_eq!(cmp.first_divergent_frame, Some(8));
    assert_eq!(cmp.max_abs_deviation, 1);

    // and the unchanged pair agrees
    let same = compare_programs(&base, &base.clone(), 8).unwrap();
    assert!(same.divergence.identical);
    assert_eq!(same.divergence.first, None);
    assert_eq!(same.max_abs_deviation, 0);
}

#[test]
fn uncompared_entries_are_reported_not_hidden() {
    let mut a: BTreeMap<u64, [u8; 32]> = BTreeMap::new();
    a.insert(0, [1u8; 32]);
    a.insert(1, [2u8; 32]);
    let mut b: BTreeMap<u64, [u8; 32]> = BTreeMap::new();
    b.insert(0, [1u8; 32]);

    let d = first_divergence(&a, &b);
    assert_eq!(d.compared, 1);
    assert_eq!(d.uncompared, 1);

    // nothing in common is not an agreement
    let mut c: BTreeMap<u64, [u8; 32]> = BTreeMap::new();
    c.insert(9, [3u8; 32]);
    let e = first_divergence(&a, &c);
    assert_eq!(e.compared, 0);
    assert_eq!(e.uncompared, 3);
    assert!(!e.identical);
}

#[test]
fn a_zero_checkpoint_interval_is_refused() {
    assert_eq!(
        checkpoint_log(&flat(), 0).unwrap_err(),
        motion_replay_cert::MotionError::NotPositive
    );
}
