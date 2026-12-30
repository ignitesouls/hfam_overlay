//! seed_file.rs: reads `seed_data.bin`, the encrypted list of this seed's
//! shard checks (and its O Mother check) that Dionysus puts in the overlay
//! folder.
//!
//! Why: on Dionysus seeds the shards are handed out by event scripts, so the
//! overlay can't work out from the regulation which checks hold them. With
//! this file it knows exactly, from the start, even after a restart. It sends
//! the list to the website (competition.rs), which counts shards from it.
//!
//! Why encrypted: so players can't open the file and read where the shards
//! are. The key is built into the overlay (see build.rs and the
//! HFAM_SEED_KEY note in README.md), so this stops casual peeking, not a
//! determined reverse engineer.
//!
//! File layout:
//!   bytes 0..8    "HFAMSD01" (format name and version)
//!   bytes 8..20   a random 12-byte nonce, new for every file
//!   bytes 20..    AES-256-GCM ciphertext + 16-byte tag, with "HFAMSD01" as
//!                 associated data (so the header can't be swapped)
//! Decrypted, it's UTF-8 JSON:
//!   {"version": 1, "seed": "<name>", "shard_checks": [flag, ...],
//!    "o_mother_check": flag or null,
//!    "package_files": {"<path>": "<sha256 hex>", ...},   (optional)
//!    "mod_files": {"<path>": "<sha256 hex>", ...},       (optional)
//!    "profile_sha256": "<sha256 hex>",                   (optional)
//!    "profile_paths": ["<path>", ...],                   (optional)
//!    "dll_files": ["<path>", ...]}                         (optional)
//! Each flag is the check's `flag_id` in the overlay's checks list
//! (data/engus/2v2_dlc_checks.json). `package_files` lists every file in the
//! seed's package folder (paths relative to it), `mod_files` the same for its
//! mods folder, and `dll_files` every DLL the seed ships (relative to the seed
//! folder). `profile_sha256` and `profile_paths` are about its Mod Engine
//! profile, dionysus.me3: the file's hash, and everything it loads. The
//! anticheat (integrity.rs, me3_mods.rs) compares all of it with what's there.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde::Deserialize;

pub const FILE_NAME: &str = "seed_data.bin";
const MAGIC: &[u8; 8] = b"HFAMSD01";
const TAG_LEN: usize = 16;

// Made by build.rs from the HFAM_SEED_KEY environment variable at build time:
// `const SEED_KEY_PARTS: Option<([u8; 32], [u8; 32])>`. The key is the two
// parts XORed together, so it never sits in the DLL as one readable run of bytes.
include!(concat!(env!("OUT_DIR"), "/seed_key.rs"));

/// What the file says about this seed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeedFile {
    pub shard_checks: Vec<i32>,
    pub o_mother_check: Option<i32>,
    /// Package file → SHA-256 (lower-case hex). Paths in lower case with "/".
    pub package_files: BTreeMap<String, String>,
    /// The same for the mods folder.
    pub mod_files: BTreeMap<String, String>,
    /// Everything the seed's profile loads, relative to the seed folder.
    pub profile_paths: Vec<String>,
    /// SHA-256 of the profile (lower-case hex).
    pub profile_sha256: Option<String>,
    /// DLLs the seed ships, relative to the seed folder, lower case with "/".
    pub dll_files: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Contents {
    version: u32,
    #[serde(default)]
    #[allow(dead_code)] // kept in the file for organizers; the overlay doesn't need it
    seed: String,
    shard_checks: Vec<i32>,
    #[serde(default)]
    o_mother_check: Option<i32>,
    #[serde(default)]
    package_files: BTreeMap<String, String>,
    #[serde(default)]
    mod_files: BTreeMap<String, String>,
    #[serde(default)]
    profile_paths: Vec<String>,
    #[serde(default)]
    profile_sha256: Option<String>,
    #[serde(default)]
    dll_files: Vec<String>,
}

/// Reads `seed_data.bin` from the overlay folder.
/// Ok(None) = no file (not a Dionysus seed, or an older one): carry on as before.
/// Err = the file is there but can't be used; the message says why.
pub fn load(directory: &Path) -> Result<Option<SeedFile>, String> {
    let path = directory.join(FILE_NAME);
    if !path.exists() {
        return Ok(None);
    }
    let Some(key) = built_in_key() else {
        return Err(format!(
            "{FILE_NAME} found, but this overlay was built without HFAM_SEED_KEY, so it can't read it"
        ));
    };
    let bytes = fs::read(&path).map_err(|error| format!("Could not read {FILE_NAME}: {error}"))?;
    let plain = decrypt(&bytes, &key)?;
    parse(&plain).map(Some)
}

/// The key from build.rs, or None if the overlay was built without one.
fn built_in_key() -> Option<[u8; 32]> {
    SEED_KEY_PARTS.map(|(masked, mask)| {
        // black_box stops the compiler from working the key out at build time
        // and storing it whole.
        let masked = std::hint::black_box(masked);
        let mut key = [0u8; 32];
        for (index, byte) in key.iter_mut().enumerate() {
            *byte = masked[index] ^ mask[index];
        }
        key
    })
}

fn decrypt(bytes: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, String> {
    if bytes.len() < MAGIC.len() + NONCE_LEN + TAG_LEN || &bytes[..MAGIC.len()] != MAGIC {
        return Err(format!("{FILE_NAME} isn't in the expected format"));
    }
    let (nonce, sealed) = bytes[MAGIC.len()..].split_at(NONCE_LEN);
    let key = UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| "The built-in seed key is invalid".to_string())?;
    let nonce = Nonce::try_assume_unique_for_key(nonce)
        .map_err(|_| format!("{FILE_NAME} has a broken header"))?;
    let mut in_out = sealed.to_vec();
    // Fails if the key is wrong or a single byte was changed.
    let plain = key
        .open_in_place(nonce, Aad::from(&MAGIC[..]), &mut in_out)
        .map_err(|_| {
            format!("{FILE_NAME} couldn't be decrypted (wrong key, or the file was changed)")
        })?;
    Ok(plain.to_vec())
}

fn parse(plain: &[u8]) -> Result<SeedFile, String> {
    let contents: Contents = serde_json::from_slice(plain)
        .map_err(|error| format!("{FILE_NAME} has unreadable contents: {error}"))?;
    if contents.version != 1 {
        return Err(format!(
            "{FILE_NAME} is version {}, but this overlay reads version 1",
            contents.version
        ));
    }
    let mut shard_checks: Vec<i32> = contents
        .shard_checks
        .into_iter()
        .filter(|&flag| flag >= 0)
        .collect();
    shard_checks.sort_unstable();
    shard_checks.dedup();
    let normalize = crate::overlay::integrity::normalize_relative;
    let hashes = |files: BTreeMap<String, String>| -> BTreeMap<String, String> {
        files
            .into_iter()
            .map(|(path, hash)| (normalize(&path), hash.to_lowercase()))
            .collect()
    };
    Ok(SeedFile {
        shard_checks,
        o_mother_check: contents.o_mother_check.filter(|&flag| flag >= 0),
        package_files: hashes(contents.package_files),
        mod_files: hashes(contents.mod_files),
        profile_paths: contents.profile_paths,
        profile_sha256: contents.profile_sha256.map(|hash| hash.to_lowercase()),
        dll_files: contents
            .dll_files
            .iter()
            .map(|path| normalize(path))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::{SeedFile, decrypt, parse};

    /// Key 00 01 02 ... 1f, used only by these tests.
    fn test_key() -> [u8; 32] {
        let mut key = [0u8; 32];
        for (index, byte) in key.iter_mut().enumerate() {
            *byte = index as u8;
        }
        key
    }

    /// A file made by a separate AES-256-GCM implementation (Python's
    /// `cryptography`) with the test key and nonce 00 01 ... 0b, holding
    /// {"version":1,"seed":"test","shard_checks":[2046410800,2049430850],"o_mother_check":2049430800}.
    /// Proves the overlay reads what Dionysus will write.
    const TEST_FILE_HEX: &str = "4846414d53443031000102030405060708090a0b3c20a07eb796ab74e363adba9dcb0b08e6b2a50ed20f3a0f4c45c9a76e0161c0654fcd94caa279eb569e24dfb8b31e0cdf6958bd6afa91ea0bae1e2a28dbc0dead10e4158cbc49157431d8318ce76b8b53a8f35046576a5ccecda6fc488d77b3db82150cd1f5bd3628fbfcfb5d47";

    fn test_file() -> Vec<u8> {
        (0..TEST_FILE_HEX.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&TEST_FILE_HEX[index..index + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn reads_a_file_written_elsewhere() {
        let plain = decrypt(&test_file(), &test_key()).expect("decrypts");
        assert_eq!(
            parse(&plain).expect("parses"),
            SeedFile {
                shard_checks: vec![2046410800, 2049430850],
                o_mother_check: Some(2049430800),
                ..Default::default()
            }
        );
    }

    #[test]
    fn refuses_a_changed_file() {
        let mut file = test_file();
        let last = file.len() - 1;
        file[last] ^= 1;
        assert!(decrypt(&file, &test_key()).is_err());
    }

    #[test]
    fn refuses_the_wrong_key() {
        let mut key = test_key();
        key[0] ^= 1;
        assert!(decrypt(&test_file(), &key).is_err());
    }

    #[test]
    fn refuses_other_files() {
        assert!(decrypt(b"not a seed file at all, just text", &test_key()).is_err());
        assert!(decrypt(b"HFAMSD01", &test_key()).is_err());
    }

    #[test]
    fn tidies_the_list_and_checks_the_version() {
        let file = parse(br#"{"version":1,"shard_checks":[5,3,5,-1]}"#).unwrap();
        assert_eq!(
            file,
            SeedFile {
                shard_checks: vec![3, 5],
                ..Default::default()
            }
        );
        assert!(parse(br#"{"version":2,"shard_checks":[]}"#).is_err());
    }

    #[test]
    fn reads_the_anticheat_lists() {
        let file = parse(
            br#"{"version":1,"shard_checks":[1],
                "package_files":{"Map\\M10.msb":"ABCDEF","regulation.bin":"0123"},
                "mod_files":{"winter\\Snow.tpf":"FF00"},
                "profile_sha256":"AB12","profile_paths":["package","mods/winter"],
                "dll_files":["bin\\me3_mod_host.dll"]}"#,
        )
        .unwrap();
        assert_eq!(
            file.package_files.get("map/m10.msb").map(String::as_str),
            Some("abcdef")
        );
        assert_eq!(
            file.package_files.get("regulation.bin").map(String::as_str),
            Some("0123")
        );
        assert_eq!(
            file.mod_files.get("winter/snow.tpf").map(String::as_str),
            Some("ff00")
        );
        assert_eq!(file.profile_sha256.as_deref(), Some("ab12"));
        assert_eq!(file.profile_paths, ["package", "mods/winter"]);
        assert!(file.dll_files.contains("bin/me3_mod_host.dll"));
    }
}
