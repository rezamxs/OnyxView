//! Playlist rules, ported from `onyxview/playlist.py` (pure logic, no UI).
//!
//! * Unsupported files are skipped, never an error.
//! * Duplicates (same resolved path) are kept once.
//! * Exactly ONE file -> the playlist is every supported file in its folder.
//! * More than one file -> exactly those files, grouped by parent folder in
//!   argument order, natural-sorted inside each folder.
//! * A folder -> its supported files (non-recursive), natural-sorted.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Image,
    Animated,
    Unsupported,
}

impl Kind {
    /// The label the Python app and the recorded cases use.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Video => "video",
            Kind::Audio => "audio",
            Kind::Image => "image",
            Kind::Animated => "animated",
            Kind::Unsupported => "unsupported",
        }
    }
}

pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "m4v", "mpg", "mpeg", "ts", "m2ts", "3gp",
    "ogv", "rm", "rmvb",
];
pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "oga", "opus", "wma", "amr", "aiff",
];
/// Animated WebP is shown as a still (first frame), like the Python app.
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jfif", "jpe", "png", "bmp", "tiff", "tif", "ico", "svg", "webp", "avif",
    "heic", "heif",
];
pub const ANIMATED_EXTS: &[&str] = &["gif", "apng"];

/// Python's `Path(p).suffix`: a leading dot alone (".hidden") is no suffix.
fn ext(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn classify(path: &Path) -> Kind {
    let e = ext(path);
    let e = e.as_str();
    if VIDEO_EXTS.contains(&e) {
        Kind::Video
    } else if AUDIO_EXTS.contains(&e) {
        Kind::Audio
    } else if ANIMATED_EXTS.contains(&e) {
        Kind::Animated
    } else if IMAGE_EXTS.contains(&e) {
        Kind::Image
    } else {
        Kind::Unsupported
    }
}

pub fn is_supported(path: &Path) -> bool {
    classify(path) != Kind::Unsupported
}

/// Value of a Unicode decimal digit (Python's `\d` + `int()`).
// shortcut: only ASCII, Arabic-Indic, Extended Arabic-Indic, Devanagari and
// full-width digits count; other Nd scripts sort as text. Add a Unicode Nd
// table if users name files in those scripts.
fn digit(c: char) -> Option<u32> {
    let cp = c as u32;
    [0x30, 0x660, 0x6F0, 0x966, 0xFF10]
        .iter()
        .find(|&&zero| (zero..zero + 10).contains(&cp))
        .map(|&zero| cp - zero)
}

/// Natural order: `file2` < `file10`, case-insensitive, like `natural_key()`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        // text part (may be empty), then a digit run, alternating
        let tx: String = std::iter::from_fn(|| x.next_if(|c| digit(*c).is_none())).collect();
        let ty: String = std::iter::from_fn(|| y.next_if(|c| digit(*c).is_none())).collect();
        match tx.cmp(&ty) {
            Ordering::Equal => {}
            o => return o,
        }
        let nx: String = std::iter::from_fn(|| x.next_if(|c| digit(*c).is_some()))
            .map(|c| char::from_digit(digit(c).unwrap_or(0), 10).unwrap_or('0'))
            .collect();
        let ny: String = std::iter::from_fn(|| y.next_if(|c| digit(*c).is_some()))
            .map(|c| char::from_digit(digit(c).unwrap_or(0), 10).unwrap_or('0'))
            .collect();
        match (nx.is_empty(), ny.is_empty()) {
            (true, true) => return Ordering::Equal, // both strings ended
            (true, false) => return Ordering::Less, // shorter key list sorts first
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        let (sx, sy) = (nx.trim_start_matches('0'), ny.trim_start_matches('0'));
        match sx.len().cmp(&sy.len()).then_with(|| sx.cmp(sy)) {
            Ordering::Equal => {}
            o => return o,
        }
    }
}

/// The name shown in the list: exactly as on disk (never digit-converted).
pub fn display_name(p: &Path) -> String {
    name_of(p)
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn sort_natural(files: &mut [PathBuf]) {
    files.sort_by(|a, b| natural_cmp(&name_of(a), &name_of(b)));
}

/// Supported files directly inside `folder`, natural-sorted. Unreadable -> empty.
fn files_in_folder(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_supported(p))
        .collect();
    sort_natural(&mut files);
    files
}

pub fn resolved_key(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// How many given FILE inputs are unsupported (for the "skipped" toast).
pub fn count_unsupported(paths: &[PathBuf]) -> usize {
    paths
        .iter()
        .filter(|p| p.is_file() && !is_supported(p))
        .count()
}

/// One playlist from mixed inputs (files and/or folders); see module docs.
pub fn build_playlist(paths: &[PathBuf]) -> Vec<PathBuf> {
    let files: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
    let has_dir = paths.iter().any(|p| p.is_dir());
    if files.len() == 1 && !has_dir {
        let only = files[0];
        return match only.parent() {
            Some(parent) if is_supported(only) => {
                files_in_folder(if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                })
            }
            _ => Vec::new(),
        };
    }
    // grouped by parent folder in argument order
    let mut groups: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    let mut add = |f: PathBuf| {
        if !is_supported(&f) {
            return;
        }
        let parent = f.parent().map(Path::to_path_buf).unwrap_or_default();
        match groups.iter_mut().find(|(k, _)| *k == parent) {
            Some((_, v)) => v.push(f),
            None => groups.push((parent, vec![f])),
        }
    };
    for p in paths {
        if p.is_dir() {
            files_in_folder(p).into_iter().for_each(&mut add);
        } else if p.is_file() {
            add(p.clone());
        } // anything else (missing path) is ignored
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, mut v) in groups {
        sort_natural(&mut v);
        for f in v {
            if seen.insert(resolved_key(&f)) {
                out.push(f);
            }
        }
    }
    out
}

/// Where playback starts: the opened file when ONE file was opened (the
/// playlist is its folder), else 0.
pub fn start_index(paths: &[PathBuf], playlist: &[PathBuf]) -> usize {
    let files: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
    if files.len() != 1 || paths.iter().any(|p| p.is_dir()) {
        return 0;
    }
    let norm = |s: String| if cfg!(windows) { s.to_lowercase() } else { s };
    let target_name = norm(name_of(files[0]));
    let target = norm(resolved_key(files[0]));
    playlist
        .iter()
        // cheap name check first: canonicalize is a syscall, folders can be big
        .position(|p| norm(name_of(p)) == target_name && norm(resolved_key(p)) == target)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Open with" is registered for exactly the extensions the app plays.
    #[test]
    fn open_with_script_covers_every_extension() {
        let script = include_str!("../../scripts/register_open_with.ps1");
        let list = &script[script.find("$Extensions = @(").expect("list")..];
        let list = &list[..list.find(')').expect("end")];
        let mut registered: Vec<&str> = list
            .split('"')
            .filter_map(|s| s.strip_prefix('.'))
            .collect();
        let mut ours: Vec<&str> = [VIDEO_EXTS, AUDIO_EXTS, IMAGE_EXTS, ANIMATED_EXTS].concat();
        registered.sort_unstable();
        ours.sort_unstable();
        assert_eq!(registered, ours);
    }

    /// The Inno Setup installer registers every extension the app plays.
    #[test]
    fn installer_covers_every_extension() {
        let iss = include_str!("../installer/onyxview.iss");
        let mut ours: Vec<&str> = [VIDEO_EXTS, AUDIO_EXTS, IMAGE_EXTS, ANIMATED_EXTS].concat();
        ours.sort_unstable();
        for ext in ours {
            assert!(
                iss.contains(&format!("Software\\Classes\\.{ext}\\OpenWithProgids")),
                "installer missing OpenWithProgids for .{ext}"
            );
            assert!(
                iss.contains(&format!("ValueName: \".{ext}\"")),
                "installer missing SupportedTypes for .{ext}"
            );
        }
    }
}
