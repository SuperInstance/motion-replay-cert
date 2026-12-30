//! The declared format rules, the canonical encoding, and the digest.

use honest_core::Sha256;
use motion_replay_cert::{
    Keyframe, MotionError, MotionProgram, QFormat, Resolved, Stream, PROGRAM_DOMAIN,
};

fn program() -> MotionProgram {
    let q = QFormat::q16();
    MotionProgram {
        frame_count: 8,
        streams: vec![Stream { channel: 0, q }, Stream { channel: 3, q }],
        keys: vec![
            Keyframe {
                frame: 0,
                channel: 0,
                value: 0,
            },
            Keyframe {
                frame: 0,
                channel: 3,
                value: -1024,
            },
            Keyframe {
                frame: 4,
                channel: 0,
                value: 65_536,
            },
            Keyframe {
                frame: 6,
                channel: 3,
                value: 2048,
            },
        ],
    }
}

#[test]
fn a_valid_program_has_exactly_one_byte_string() {
    let p = program();
    p.validate().unwrap();
    let a = p.encode().unwrap();
    let b = program().encode().unwrap();
    assert_eq!(a, b, "two equal programs encoded differently");
    assert_eq!(&a[..PROGRAM_DOMAIN.len()], PROGRAM_DOMAIN);
}

#[test]
fn the_digest_commits_to_the_declared_format_not_only_the_integers() {
    let p = program();
    let mut other = p.clone();
    other.streams[0].q.frac_bits = 15;
    // the keys are identical integers; only their declared meaning differs
    assert_eq!(p.keys, other.keys);
    other.validate().unwrap();
    assert_ne!(
        p.digest().unwrap(),
        other.digest().unwrap(),
        "the digest ignored the declared Q format"
    );
}

#[test]
fn every_key_change_moves_the_digest() {
    let p = program();
    let base = p.digest().unwrap();
    for i in 0..p.keys.len() {
        let mut q = p.clone();
        q.keys[i].value += 1;
        assert_ne!(q.digest().unwrap(), base, "key {i} did not move the digest");
    }
}

#[test]
fn every_single_bit_flip_moves_the_digest() {
    let p = program();
    let bytes = p.encode().unwrap();
    let base = p.digest().unwrap();
    let mut flips = 0u64;
    for bit in 0..bytes.len() * 8 {
        let mut buf = bytes.clone();
        buf[bit / 8] ^= 1u8 << (bit % 8);
        let d = Sha256::digest_parts(&[&buf]);
        assert_ne!(d, base, "bit {bit} did not move the digest");
        flips += 1;
    }
    assert_eq!(flips, (bytes.len() * 8) as u64);
}

#[test]
fn declared_rules_are_refused_not_repaired() {
    let base = program();

    let mut no_frames = base.clone();
    no_frames.frame_count = 0;
    assert_eq!(no_frames.validate(), Err(MotionError::EmptyProgram));

    let mut no_streams = base.clone();
    no_streams.streams.clear();
    assert_eq!(no_streams.validate(), Err(MotionError::EmptyProgram));

    let mut duplicate = base.clone();
    duplicate.streams[1].channel = 0;
    assert_eq!(duplicate.validate(), Err(MotionError::DuplicateChannel(0)));

    let mut unsorted_streams = base.clone();
    unsorted_streams.streams.swap(0, 1);
    assert_eq!(
        unsorted_streams.validate(),
        Err(MotionError::UnsortedStreams)
    );

    let mut no_initial = base.clone();
    no_initial
        .keys
        .retain(|k| !(k.frame == 0 && k.channel == 3));
    assert_eq!(
        no_initial.validate(),
        Err(MotionError::MissingInitialKey(3))
    );

    let mut unsorted = base.clone();
    unsorted.keys.swap(2, 3);
    assert_eq!(unsorted.validate(), Err(MotionError::UnsortedKeys));

    let mut repeated = base.clone();
    repeated.keys[2] = repeated.keys[1];
    assert_eq!(repeated.validate(), Err(MotionError::UnsortedKeys));

    // an undeclared channel on a key that is not a frame-0 key, so the
    // initial-key rule does not fire first
    let mut unknown = base.clone();
    unknown.keys[3].channel = 9;
    assert_eq!(unknown.validate(), Err(MotionError::UnknownChannel(9)));

    let mut past_end = base.clone();
    past_end.keys[3].frame = 8;
    assert_eq!(
        past_end.validate(),
        Err(MotionError::FramePastEnd {
            frame: 8,
            frame_count: 8
        })
    );

    let mut out_of_band = base.clone();
    out_of_band.keys[2].value = (1_i64 << 31) + 1;
    assert_eq!(
        out_of_band.validate(),
        Err(MotionError::ValueOutOfBand {
            channel: 0,
            value: (1_i64 << 31) + 1
        })
    );

    let mut too_many_frames = base.clone();
    too_many_frames.frame_count = (1_u64 << 32) + 1;
    assert_eq!(too_many_frames.validate(), Err(MotionError::BadFormat));
}

#[test]
fn nothing_is_encoded_hashed_or_resolved_from_an_invalid_program() {
    let mut p = program();
    p.keys[0].value = i64::MAX;
    assert!(p.encode().is_err());
    assert!(p.digest().is_err());
    assert!(Resolved::new(&p).is_err());
}

#[test]
fn channels_hold_their_last_key() {
    let r = Resolved::new(&program()).unwrap();
    assert_eq!(r.channels, vec![0, 3]);
    assert_eq!(
        r.values[0],
        vec![0, 0, 0, 0, 65_536, 65_536, 65_536, 65_536]
    );
    assert_eq!(
        r.values[1],
        vec![-1024, -1024, -1024, -1024, -1024, -1024, 2048, 2048]
    );
}

#[test]
fn a_window_fingerprint_commits_to_its_own_bounds() {
    let r = Resolved::new(&program()).unwrap();
    assert_eq!(r.window_frames(0, 4).unwrap(), (0, 4));
    assert_eq!(r.window_frames(1, 4).unwrap(), (4, 8));
    assert_eq!(
        r.window_frames(2, 4).unwrap_err(),
        MotionError::FramePastEnd {
            frame: 8,
            frame_count: 8
        }
    );
    // the same frames under a different declared window length is a
    // different increment
    assert_ne!(
        r.window_digest(0, 4).unwrap(),
        r.window_digest(0, 8).unwrap()
    );
    assert_eq!(r.windows(0).unwrap_err(), MotionError::NotPositive);
}

#[test]
fn an_unusable_declared_format_is_refused() {
    assert_eq!(QFormat::new(63, 0, 1).unwrap_err(), MotionError::BadFormat);
    assert_eq!(QFormat::new(16, 1, 0).unwrap_err(), MotionError::BadFormat);
    assert!(QFormat::new(62, i64::MIN, i64::MAX).is_ok());
}
