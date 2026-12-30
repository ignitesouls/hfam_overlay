//! me3_mods.rs: which mods Mod Engine 3 really put into the game. Part of the
//! light anticheat (integrity.rs), so nothing here is ever shown to the player.
//!
//! Why not just look at the seed's .me3 profile? Because a player can leave it
//! alone and start the game with another one. me3 itself says what it loaded,
//! in two places that the game (and so the overlay) can find through
//! environment variables:
//!
//!   ME3_LAUNCHER_HOST_CONFIG_PATH   me3 up to 0.13: a small TOML file with every
//!                                   package (folder of files) and native (DLL)
//!   ME3_TELEMETRY_LOG_FILE_PATH     every version: me3's log, which gets a line
//!                                   "override=<file>" each time the game opens
//!                                   a mod's file instead of its own
//!
//! The seed's own profile, dionysus.me3, is listed in seed_data.bin: everything
//! it loads, and its hash. Any other package or DLL is an extra mod. Seeds built
//! before that list existed only get the simpler check: is it in the seed's own
//! `package` or `mods` folder?
//!
//! Only names are reported, never where something is on the player's PC.
//! (Whether the files inside those two folders were changed is checked in
//! integrity.rs, against the hashes from Dionysus.)

use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::overlay::integrity::sha256_file;

/// At most this many names are sent.
const MAX_NAMES: usize = 50;
/// The profile a seed's launch file starts, in the seed's folder.
const PROFILE_NAME: &str = "dionysus.me3";
/// At most this much of the log is read per check. The rest waits for the next one.
const MAX_READ: u64 = 8 * 1024 * 1024;
/// If nothing about mods could be read by now, say so. The game opens the
/// seed's files long before this.
const GIVE_UP_AFTER: Duration = Duration::from_secs(5 * 60);

/// What was found. Field names are what the website expects.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Me3Report {
    /// "waiting" (nothing read yet), "ok", "extra" (mods from outside the seed)
    /// or "unknown" (me3's list and log say nothing about mods).
    pub status: &'static str,
    /// Names of the extra packages, DLLs or files.
    pub extra: Vec<String>,
}

/// The part of me3's launch file that matters here. serde skips everything else in it.
#[derive(Deserialize)]
struct LaunchFile {
    #[serde(default)]
    packages: Vec<Entry>,
    #[serde(default)]
    natives: Vec<Entry>,
    #[serde(default)]
    early_natives: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: PathBuf,
    /// Profiles can switch a mod off without removing it.
    #[serde(default = "on")]
    enabled: bool,
}

fn on() -> bool {
    true
}

/// Follows what me3 loads while the game runs.
pub struct Me3Watch {
    /// The seed's folder, tidied (see `tidy`).
    seed: String,
    /// Everything the seed's own profile loads, tidied. Empty = an older seed without this list.
    profile_paths: Vec<String>,
    /// Where Windows keeps saves: me3 redirects those too, and they aren't mods.
    saves: Option<String>,
    log: Option<PathBuf>,
    /// How far into the log we've read.
    position: u64,
    /// An unfinished last line, kept for the next read.
    unfinished: Vec<u8>,
    /// true once me3's launch file or its log told us about at least one mod.
    informed: bool,
    started: Instant,
    extra: BTreeSet<String>,
}

impl Me3Watch {
    /// Checks the profile and reads me3's launch file. Call `update` now and
    /// then to follow the log. `profile_paths` and `profile_sha256` come from seed_data.bin.
    pub fn new(seed_dir: &Path, profile_paths: &[String], profile_sha256: Option<&str>) -> Self {
        let mut watch = Self {
            seed: real_path(seed_dir),
            profile_paths: profile_paths
                .iter()
                .map(|path| real_path(&seed_dir.join(path)))
                .collect(),
            saves: env::var("APPDATA").ok().map(|path| tidy(&path)),
            log: path_from_env("ME3_TELEMETRY_LOG_FILE_PATH"),
            position: 0,
            unfinished: Vec::new(),
            informed: false,
            started: Instant::now(),
            extra: BTreeSet::new(),
        };
        if let Some(expected) = profile_sha256 {
            watch.check_profile(&seed_dir.join(PROFILE_NAME), expected);
        }
        let launch_file = path_from_env("ME3_LAUNCHER_HOST_CONFIG_PATH")
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| toml::from_str::<LaunchFile>(&text).ok());
        if let Some(launch) = launch_file {
            watch.informed = true;
            // A folder that isn't there loads nothing, like `mods/winter` when
            // the player left the winter look out.
            let loads = |entry: &&Entry| entry.enabled && entry.path.exists();
            for package in launch.packages.iter().filter(loads) {
                watch.check(&package.path, Kind::Package);
            }
            let natives = launch.natives.iter().chain(&launch.early_natives);
            for native in natives.filter(loads) {
                watch.check(&native.path, Kind::Native);
            }
        }
        watch
    }

    /// Reads what's new in the log and says what's known so far.
    pub fn update(&mut self) -> Me3Report {
        if let Some(new_text) = self.read_log() {
            self.read_lines(&new_text);
        }
        Me3Report {
            status: if !self.extra.is_empty() {
                "extra"
            } else if self.informed {
                "ok"
            } else if self.started.elapsed() < GIVE_UP_AFTER {
                "waiting"
            } else {
                "unknown"
            },
            extra: self.extra.iter().take(MAX_NAMES).cloned().collect(),
        }
    }

    fn read_log(&mut self) -> Option<Vec<u8>> {
        let mut file = fs::File::open(self.log.as_ref()?).ok()?;
        file.seek(SeekFrom::Start(self.position)).ok()?;
        let mut bytes = Vec::new();
        let read = file.take(MAX_READ).read_to_end(&mut bytes).ok()?;
        self.position += read as u64;
        Some(bytes)
    }

    fn read_lines(&mut self, new_text: &[u8]) {
        self.unfinished.extend_from_slice(new_text);
        // Only whole lines: me3 may be halfway through writing the last one.
        let Some(end) = self.unfinished.iter().rposition(|&byte| byte == b'\n') else {
            return;
        };
        let rest = self.unfinished.split_off(end + 1);
        let lines = std::mem::replace(&mut self.unfinished, rest);
        for line in String::from_utf8_lossy(&lines).lines() {
            if let Some(path) = overridden_file(line) {
                self.informed = true;
                self.check(Path::new(path), Kind::File);
            }
        }
    }

    /// The launch file never changes the profile, so a different hash means it was edited.
    fn check_profile(&mut self, profile: &Path, expected: &str) {
        let problem = match sha256_file(profile) {
            Some(hash) if hash == expected => return,
            Some(_) => "changed",
            None => "missing",
        };
        self.extra.insert(format!("{PROFILE_NAME} ({problem})"));
    }

    /// Notes the package, DLL or file if it isn't the seed's own.
    fn check(&mut self, path: &Path, kind: Kind) {
        let text = path.to_string_lossy();
        let quick = tidy(&text);
        if self.is_expected(&quick, kind) || self.is_expected(&real_path(path), kind) {
            return;
        }
        if self.extra.len() < MAX_NAMES {
            self.extra.insert(last_name(&text));
        }
    }

    /// `path` must be tidied.
    fn is_expected(&self, path: &str, kind: Kind) -> bool {
        let in_mod_folder = || {
            is_inside(path, &format!("{}\\package", self.seed))
                || is_inside(path, &format!("{}\\mods", self.seed))
        };
        match kind {
            // Files inside the seed's folders are compared with their hashes in integrity.rs.
            Kind::File => {
                in_mod_folder() || self.saves.as_ref().is_some_and(|dir| is_inside(path, dir))
            }
            _ if !self.profile_paths.is_empty() => {
                self.profile_paths.iter().any(|own| own.as_str() == path)
            }
            Kind::Package => in_mod_folder(),
            // integrity.rs compares the seed's DLLs with the seed's own list.
            Kind::Native => is_inside(path, &self.seed),
        }
    }
}

/// What me3 loaded.
#[derive(Clone, Copy)]
enum Kind {
    /// A folder of files.
    Package,
    /// A DLL.
    Native,
    /// One file, from the log.
    File,
}

/// me3 writes its variables as JSON, so a path arrives as "C:\\Games\\log.txt", quotes included.
fn path_from_env(name: &str) -> Option<PathBuf> {
    serde_json::from_str::<PathBuf>(&env::var(name).ok()?).ok()
}

/// The file from a log line like
/// "INFO create_file_w: me3_mod_host::filesystem: override=D:\HFaM\package\regulation.bin".
fn overridden_file(line: &str) -> Option<&str> {
    let (_, path) = line.split_once("override=")?;
    let path = path.trim().trim_matches('"');
    (!path.is_empty()).then_some(path)
}

/// The path with shortcuts (links, substituted drives) followed, if it exists.
fn real_path(path: &Path) -> String {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    tidy(&real.to_string_lossy())
}

/// One spelling per path, so two of them can be compared: lower case, "\"
/// between folders, no "\\?\" in front, "." and ".." worked out.
fn tidy(path: &str) -> String {
    let lower = path.to_lowercase().replace('/', "\\");
    let plain = lower.strip_prefix("\\\\?\\").unwrap_or(&lower);
    let mut parts: Vec<&str> = Vec::new();
    for part in plain.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("\\")
}

/// Is `path` the folder `dir`, or something in it? Both tidied.
fn is_inside(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// "D:\Mods\Easy mode\" → "Easy mode".
fn last_name(path: &str) -> String {
    path.trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(seed: &str) -> Me3Watch {
        Me3Watch {
            seed: tidy(seed),
            profile_paths: Vec::new(),
            saves: Some(tidy("C:\\Users\\Ann\\AppData\\Roaming")),
            log: None,
            position: 0,
            unfinished: Vec::new(),
            informed: false,
            started: Instant::now(),
            extra: BTreeSet::new(),
        }
    }

    #[test]
    fn tidies_paths() {
        assert_eq!(
            tidy("\\\\?\\D:\\Seeds\\HFaM 1\\bin\\..\\./Package/"),
            "d:\\seeds\\hfam 1\\package"
        );
        assert!(is_inside("d:\\a\\mods\\winter", "d:\\a\\mods"));
        assert!(!is_inside("d:\\a\\mods2\\x", "d:\\a\\mods"));
        assert_eq!(last_name("D:\\Mods\\Easy mode\\"), "Easy mode");
    }

    #[test]
    fn knows_the_seeds_own_mods() {
        let mut watch = watch("D:\\Seeds\\HFaM 1");
        watch.check(
            Path::new("D:\\Seeds\\HFaM 1\\bin\\..\\package"),
            Kind::Package,
        );
        watch.check(Path::new("d:/seeds/hfam 1/mods/winter/"), Kind::Package);
        watch.check(
            Path::new("D:\\Seeds\\HFaM 1\\HfamOverlay\\hfam_overlay.dll"),
            Kind::Native,
        );
        assert_eq!(watch.update().status, "waiting");
        assert!(watch.extra.is_empty());

        // Another folder, one with a similar name, and one added inside the seed's folder.
        watch.check(Path::new("D:\\Mods\\Easy mode"), Kind::Package);
        watch.check(Path::new("D:\\Seeds\\HFaM 1 copy\\package"), Kind::Package);
        watch.check(Path::new("D:\\Seeds\\HFaM 1\\extra"), Kind::Package);
        watch.check(Path::new("D:\\Mods\\god.dll"), Kind::Native);
        let report = watch.update();
        assert_eq!(report.status, "extra");
        assert_eq!(report.extra, ["Easy mode", "extra", "god.dll", "package"]);
    }

    #[test]
    fn a_listed_profile_is_exact() {
        let mut watch = watch("D:\\Seeds\\HFaM 1");
        watch.profile_paths = ["package", "mods\\winter", "HfamOverlay\\hfam_overlay.dll"]
            .map(|path| tidy(&format!("D:\\Seeds\\HFaM 1\\{path}")))
            .into();
        watch.check(Path::new("D:\\Seeds\\HFaM 1\\mods/winter"), Kind::Package);
        watch.check(
            Path::new("D:\\Seeds\\HFaM 1\\HfamOverlay\\hfam_overlay.dll"),
            Kind::Native,
        );
        assert!(watch.extra.is_empty());

        // Inside the seed's folder, but not in its profile.
        watch.check(Path::new("D:\\Seeds\\HFaM 1\\mods\\easy"), Kind::Package);
        watch.check(Path::new("D:\\Seeds\\HFaM 1\\bin\\god.dll"), Kind::Native);
        assert_eq!(watch.update().extra, ["easy", "god.dll"]);
    }

    #[test]
    fn notices_an_edited_profile() {
        let dir = std::env::temp_dir().join(format!("hfam_profile_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let profile = dir.join(PROFILE_NAME);
        fs::write(&profile, b"profileVersion = \"v1\"").unwrap();
        let hash = sha256_file(&profile).unwrap();

        let mut unchanged = watch("D:\\Seeds\\HFaM 1");
        unchanged.check_profile(&profile, &hash);
        assert!(unchanged.extra.is_empty());

        fs::write(&profile, b"profileVersion = \"v1\" # and an extra package").unwrap();
        let mut edited = watch("D:\\Seeds\\HFaM 1");
        edited.check_profile(&profile, &hash);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(edited.update().extra, ["dionysus.me3 (changed)"]);
    }

    #[test]
    fn reads_the_log_line_by_line() {
        let mut watch = watch("D:\\Seeds\\HFaM 1");
        watch.read_lines(b"INFO host: Beginning host attach\nINFO create_file_w: me3_mod_host::filesystem: override=D:\\Seeds\\HFaM 1\\package\\regulation.bin\nINFO create_file_w: me3_mod_host::filesystem: override=D:\\Mo");
        assert_eq!(watch.update().status, "ok");
        // The rest of the last line, then a save file, which isn't a mod.
        watch.read_lines(b"ds\\Easy mode\\regulation.bin\r\nINFO create_file_w: override=C:\\Users\\Ann\\AppData\\Roaming\\EldenRing\\765\\HFaM.sl2\n");
        assert_eq!(watch.update().extra, ["regulation.bin"]);
    }

    #[test]
    fn reads_me3s_launch_file() {
        let launch: LaunchFile = toml::from_str(
            r#"
            game = "eldenring"
            savefile = "HFaM.sl2"
            early_natives = []

            [[natives]]
            path = 'D:\Seeds\HFaM 1\HfamOverlay\hfam_overlay.dll'
            optional = false
            load_before = []

            [[packages]]
            id = "winter"
            enabled = true
            path = 'D:\Seeds\HFaM 1\mods\winter'
            "#,
        )
        .unwrap();
        assert_eq!(launch.packages.len(), 1);
        assert_eq!(launch.natives.len(), 1);
        assert_eq!(
            launch.packages[0].path,
            Path::new("D:\\Seeds\\HFaM 1\\mods\\winter")
        );
    }
}
