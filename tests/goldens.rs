//! Golden fixtures, pinned by digest.
//!
//! The pins are self-contained: each golden file's SHA-256 is recomputed here
//! with the family's own SHA-256, so if the emitted bytes move by a single bit
//! the digest moves and the test fails. Regenerating the files is a deliberate
//! act (`cargo run --example emit_goldens`), never something a test does.

use honest_core::Sha256;
use motion_replay_cert::synth::{
    EXPERIMENT_CHANNELS, EXPERIMENT_FRAMES, EXPERIMENT_KEYS, EXPERIMENT_WINDOW,
};
use motion_replay_cert::{
    adversarial_readers, experiment_readers, synthetic_program, AgreementReport, SEED,
};

const ACCEPT: &str = include_str!("golden/agreement_accept.json");
const REFUSE: &str = include_str!("golden/agreement_refuse_inconsistent.json");

/// `SHA-256` of `tests/golden/agreement_accept.json`, byte for byte.
const ACCEPT_SHA256: &str = "fe654e2b9664bad06022e819a3c25235eb46cbdcc0faf4aeb806d01ff8127009";
/// `SHA-256` of `tests/golden/agreement_refuse_inconsistent.json`.
const REFUSE_SHA256: &str = "94be4b27c294b85d0820167c99a73f02d4b870dbde0f6c7cee09418ee60c7516";
/// `SHA-256` of the experiment program's canonical encoding.
const PROGRAM_DIGEST: &str = "9d02ef434cc14335f2b0ea6e18062811efea5dfb6ee7591b5a15a66ea2414063";

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest_parts(&[bytes]))
}

#[test]
fn the_golden_files_are_the_bytes_we_pinned() {
    assert_eq!(sha256_hex(ACCEPT.as_bytes()), ACCEPT_SHA256);
    assert_eq!(sha256_hex(REFUSE.as_bytes()), REFUSE_SHA256);
}

#[test]
fn the_accepted_report_still_renders_to_its_golden() {
    let (readers, model) = experiment_readers(SEED).unwrap();
    let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
    assert_eq!(report.verdict.code(), "ACCEPT");
    assert_eq!(report.to_json().unwrap().trim_end(), ACCEPT.trim_end());
}

#[test]
fn the_refused_report_still_renders_to_its_golden() {
    let (readers, model) = adversarial_readers(SEED).unwrap();
    let report = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None).unwrap();
    assert_eq!(report.verdict.code(), "REFUSE-INCONSISTENT");
    assert_eq!(report.to_json().unwrap().trim_end(), REFUSE.trim_end());
}

#[test]
fn the_experiment_program_digest_is_pinned() {
    let p = synthetic_program(
        SEED,
        EXPERIMENT_FRAMES,
        EXPERIMENT_CHANNELS,
        EXPERIMENT_KEYS,
    )
    .unwrap();
    // the pin is the digest itself, the same value the report carries
    assert_eq!(hex(&p.digest().unwrap()), PROGRAM_DIGEST);
}

#[test]
fn the_goldens_carry_no_determinism_claim_and_no_float() {
    // The writer has no float variant at all, so a '.' anywhere in a golden
    // would mean something other than this crate produced it.
    for body in [ACCEPT, REFUSE] {
        assert!(!body.contains("deterministic"));
        assert!(
            !body.contains('.'),
            "a golden grew a decimal point, so it was not written by this crate"
        );
    }
}
