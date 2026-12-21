//! build.rs: runs before the overlay is compiled.
//!
//! Bakes the key for seed_data.bin (src/overlay/seed_file.rs) into the DLL.
//! The key comes from the HFAM_SEED_KEY environment variable: 64 hex
//! characters (32 bytes), the same key Dionysus encrypts with. It's never
//! stored in this repository.
//!
//! The key is split into two random-looking halves that are XORed back
//! together at run time, so it doesn't appear in the DLL as one readable
//! string. Without HFAM_SEED_KEY the overlay still builds; it just can't read
//! seed_data.bin and says so.

use std::{
    collections::hash_map::RandomState,
    env, fs,
    hash::{BuildHasher, Hasher},
    path::Path,
};

fn main() {
    println!("cargo:rerun-if-env-changed=HFAM_SEED_KEY");
    let out = Path::new(&env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("seed_key.rs");

    let code = match env::var("HFAM_SEED_KEY") {
        Ok(hex) => {
            let key = parse_hex(hex.trim()).unwrap_or_else(|| {
                panic!("HFAM_SEED_KEY must be exactly 64 hex characters (32 bytes).")
            });
            let mask = random_bytes();
            let mut masked = [0u8; 32];
            for index in 0..32 {
                masked[index] = key[index] ^ mask[index];
            }
            format!(
                "const SEED_KEY_PARTS: Option<([u8; 32], [u8; 32])> = Some(({masked:?}, {mask:?}));\n"
            )
        }
        Err(_) => {
            println!(
                "cargo:warning=HFAM_SEED_KEY is not set: this build can't read seed_data.bin (shard locations)."
            );
            "const SEED_KEY_PARTS: Option<([u8; 32], [u8; 32])> = None;\n".to_string()
        }
    };
    fs::write(out, code).expect("could not write seed_key.rs");
}

/// "00ff..." (64 characters) → 32 bytes. None if it isn't exactly that.
fn parse_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut key = [0u8; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(key)
}

/// 32 unpredictable bytes using only the standard library: each RandomState
/// is seeded randomly by the operating system.
fn random_bytes() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u8(0);
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    bytes
}
