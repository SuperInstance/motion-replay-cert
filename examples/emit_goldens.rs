//! Emit the golden fixtures.
//!
//! Run with `cargo run --example emit_goldens`. Regenerating the goldens is a
//! deliberate act, not something CI does: `tests/goldens.rs` pins them by
//! digest, so a change in the emitted bytes fails the test instead of
//! silently moving the pin.

use std::fs;
use std::path::Path;

use honest_core::Sha256;
use motion_replay_cert::synth::{
    EXPERIMENT_CHANNELS, EXPERIMENT_FRAMES, EXPERIMENT_KEYS, EXPERIMENT_WINDOW,
};
use motion_replay_cert::{
    adversarial_readers, experiment_readers, synthetic_program, AgreementReport, SEED,
};

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

fn write_golden(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    let with_newline = format!("{body}\n");
    fs::write(&path, &with_newline).expect("write golden");
    println!(
        "{name} sha256={} bytes={}",
        hex(&Sha256::digest_parts(&[with_newline.as_bytes()])),
        with_newline.len()
    );
}

fn main() {
    let dir = Path::new("tests/golden");
    fs::create_dir_all(dir).expect("create tests/golden");

    let (readers, model) = experiment_readers(SEED).expect("experiment readers");
    let accept = AgreementReport::issue(&readers, &model, EXPERIMENT_WINDOW, None)
        .expect("issue accepted report");
    write_golden(
        dir,
        "agreement_accept.json",
        &accept.to_json().expect("json"),
    );

    let (bad_readers, bad_model) = adversarial_readers(SEED).expect("adversarial readers");
    let refuse = AgreementReport::issue(&bad_readers, &bad_model, EXPERIMENT_WINDOW, None)
        .expect("issue refused report");
    write_golden(
        dir,
        "agreement_refuse_inconsistent.json",
        &refuse.to_json().expect("json"),
    );

    let p = synthetic_program(
        SEED,
        EXPERIMENT_FRAMES,
        EXPERIMENT_CHANNELS,
        EXPERIMENT_KEYS,
    )
    .expect("experiment program");
    println!(
        "program_digest sha256={}",
        hex(&p.digest().expect("digest"))
    );
}
