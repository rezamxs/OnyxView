//! Subtitle files next to a video, and the encoding libVLC should read them in.
//!
//! libVLC's own fuzzy autodetect is turned off (it also picks up unrelated
//! files in the folder); we load `name.srt`/`.ass`/`.ssa`/`.vtt` and then
//! `name.fa.*` ourselves. Text that is not UTF-8 is read as Windows-1256,
//! the usual encoding of Persian subtitles made on Windows.

use std::path::{Path, PathBuf};

pub const SUB_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt"];

/// Sort key of `file` as a subtitle for a video named `stem`:
/// exact name first, then `stem.fa.*`; within each, SUB_EXTS order.
/// None = not a subtitle of this video.
pub fn rank(stem: &str, file: &str) -> Option<(u8, usize)> {
    let lower = file.to_lowercase();
    let (base, ext) = lower.rsplit_once('.')?;
    let e = SUB_EXTS.iter().position(|x| *x == ext)?;
    let stem = stem.to_lowercase();
    if base == stem {
        Some((0, e))
    } else if base.strip_suffix(".fa") == Some(stem.as_str()) {
        Some((1, e))
    } else {
        None
    }
}

/// The video's sidecar subtitles, best first.
pub fn sidecars(video: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Vec::new();
    };
    let stem = stem.to_string_lossy();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<((u8, usize), PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let r = rank(&stem, &e.file_name().to_string_lossy())?;
            Some((r, e.path()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

/// `Some("Windows-1256")` when libVLC must be told the encoding: no BOM and
/// not valid UTF-8. BOM or valid UTF-8 -> None (libVLC's default handles it).
pub fn legacy_encoding(bytes: &[u8]) -> Option<&'static str> {
    let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF]);
    if bom || std::str::from_utf8(bytes).is_ok() {
        None
    } else {
        Some("Windows-1256")
    }
}

/// The encoding for a subtitle file (unreadable -> libVLC's default).
pub fn file_encoding(path: &Path) -> Option<&'static str> {
    std::fs::read(path).ok().and_then(|b| legacy_encoding(&b))
}

/// The one encoding libVLC gets for ALL subtitle files of a video: the
/// legacy one when ANY of them needs it. Files that are valid UTF-8 still
/// read as UTF-8 (libVLC's subsdec-autodetect-utf8, on by default), so an
/// English `Film.srt` in UTF-8 next to a Windows-1256 `Film.fa.srt` both work.
pub fn encoding_for(subs: &[PathBuf]) -> Option<&'static str> {
    subs.iter().find_map(|s| file_encoding(s))
}

/// A libVLC slave URI for a local file (`file:///C:/a%20b.srt`), as libVLC's
/// own `vlc_path2uri` writes it: a UNC path `\\server\share\x.srt` is
/// `file://server/share/x.srt` (four slashes would read back as
/// `\server\...`, a path on the current drive).
pub fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    // Win32 "verbatim" prefixes (canonicalize() returns them)
    let raw = match raw.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string(),
    };
    let s = raw.replace('\\', "/");
    let (mut out, rest) = if let Some(unc) = s.strip_prefix("//") {
        (String::from("file://"), unc)
    } else if s.starts_with('/') {
        (String::from("file://"), s.as_str())
    } else {
        (String::from("file:///"), s.as_str())
    };
    for b in rest.bytes() {
        if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_exact_then_persian() {
        assert_eq!(rank("Film", "film.srt"), Some((0, 0)));
        assert_eq!(rank("Film", "Film.ASS"), Some((0, 1)));
        assert_eq!(rank("Film", "Film.fa.srt"), Some((1, 0)));
        assert_eq!(rank("Film", "Film.en.srt"), None);
        assert_eq!(rank("Film", "Film 2.srt"), None);
        assert_eq!(rank("Film", "Film.txt"), None);
        assert_eq!(rank("Film", "Film.mkv"), None);
        assert!(rank("Film", "film.vtt") < rank("Film", "film.fa.srt"));
    }

    #[test]
    fn finds_sidecars_in_order() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "Clip.mkv",
            "Clip.fa.srt",
            "Clip.vtt",
            "Clip.srt",
            "Other.srt",
            "Clip.en.srt",
        ] {
            std::fs::write(dir.path().join(f), b"x").unwrap();
        }
        let names: Vec<String> = sidecars(&dir.path().join("Clip.mkv"))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Clip.srt", "Clip.vtt", "Clip.fa.srt"]);
    }

    #[test]
    fn detects_windows_1256() {
        assert_eq!(legacy_encoding("سلام".as_bytes()), None);
        assert_eq!(legacy_encoding(b"plain ascii"), None);
        assert_eq!(legacy_encoding(&[0xEF, 0xBB, 0xBF, b'a']), None);
        assert_eq!(legacy_encoding(&[0xFF, 0xFE, b'a', 0]), None);
        // "سلام" in Windows-1256
        assert_eq!(
            legacy_encoding(&[0xD3, 0xE1, 0xC7, 0xE3]),
            Some("Windows-1256")
        );
    }

    #[test]
    fn one_legacy_file_sets_the_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let (utf8, legacy) = (dir.path().join("a.srt"), dir.path().join("a.fa.srt"));
        std::fs::write(&utf8, "سلام".as_bytes()).unwrap();
        std::fs::write(&legacy, [0xD3, 0xE1, 0xC7, 0xE3]).unwrap();
        assert_eq!(encoding_for(std::slice::from_ref(&utf8)), None);
        assert_eq!(encoding_for(&[utf8, legacy]), Some("Windows-1256"));
        assert_eq!(encoding_for(&[]), None);
    }

    #[test]
    fn uris() {
        assert_eq!(
            file_uri(Path::new(r"C:\Films\a b.fa.srt")),
            "file:///C:/Films/a%20b.fa.srt"
        );
        assert_eq!(file_uri(Path::new("/tmp/x.srt")), "file:///tmp/x.srt");
        assert_eq!(file_uri(Path::new("/t/ف.srt")), "file:///t/%D9%81.srt");
        assert_eq!(
            file_uri(Path::new(r"\\nas\films\a.srt")),
            "file://nas/films/a.srt"
        );
        assert_eq!(
            file_uri(Path::new(r"\\?\C:\Films\a.srt")),
            "file:///C:/Films/a.srt"
        );
        assert_eq!(
            file_uri(Path::new(r"\\?\UNC\nas\films\a.srt")),
            "file://nas/films/a.srt"
        );
    }
}
