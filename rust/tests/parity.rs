//! Parity with the Python app: every line of tests/cases/*.jsonl is a call
//! the ORIGINAL Python code answered (recorded by tools/record_cases.py).
//! A mismatch is a bug in the port, never in the recording.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use onyxview::{aspect, i18n, logic, playlist, thumbbook::ThumbBook};
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cases")
        .join(format!("{name}.jsonl"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(|l| serde_json::from_str(l).expect("case is JSON"))
        .collect()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|s| s.as_str().expect("string").to_string())
        .collect()
}

/// Run every case of `name` through `f`; report all mismatches at once.
fn check(name: &str, f: impl Fn(&str, &Value) -> Option<Value>) {
    let mut bad = Vec::new();
    let mut n = 0;
    for c in cases(name) {
        let Some(got) = f(c["fn"].as_str().expect("fn"), &c["args"]) else {
            continue;
        };
        n += 1;
        if got != c["out"] {
            bad.push(format!(
                "{}({}) = {got}, Python gave {}",
                c["fn"], c["args"], c["out"]
            ));
        }
    }
    assert!(n > 0, "{name}: no case ran");
    assert!(
        bad.is_empty(),
        "{name}: {} of {n} cases differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn playlist_matches_python() {
    let root = tempfile::tempdir().expect("tempdir");
    let fixture: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/fixture.json"),
        )
        .expect("fixture"),
    )
    .expect("fixture json");
    for d in strs(&fixture["dirs"]) {
        std::fs::create_dir_all(root.path().join(d)).expect("mkdir");
    }
    for f in strs(&fixture["files"]) {
        std::fs::write(root.path().join(f), b"x").expect("write");
    }
    let abs = |v: &Value| -> Vec<PathBuf> { strs(v).iter().map(|p| root.path().join(p)).collect() };
    let rel = |p: &Path| {
        p.strip_prefix(root.path())
            .expect("inside")
            .to_string_lossy()
            .replace('\\', "/")
    };
    check("playlist", |f, a| match f {
        "classify" => Some(json!(
            playlist::classify(Path::new(a[0].as_str()?)).as_str()
        )),
        "natural_sort" => {
            let mut v = strs(&a[0]);
            v.sort_by(|x, y| playlist::natural_cmp(x, y));
            Some(json!(v))
        }
        "build_playlist" => Some(json!(
            playlist::build_playlist(&abs(&a[0]))
                .iter()
                .map(|p| rel(p))
                .collect::<Vec<_>>()
        )),
        "start_index" => {
            let inp = abs(&a[0]);
            Some(json!(playlist::start_index(
                &inp,
                &playlist::build_playlist(&inp)
            )))
        }
        "count_unsupported" => Some(json!(playlist::count_unsupported(&abs(&a[0])))),
        _ => panic!("unknown fn {f}"),
    });
}

#[test]
fn failover_matches_python() {
    check("failover", |f, a| match f {
        "next_unfailed" => {
            let failed: HashSet<usize> = a[2]
                .as_array()?
                .iter()
                .map(|v| v.as_u64().unwrap_or(0) as usize)
                .collect();
            Some(json!(logic::next_unfailed(
                a[0].as_i64()?,
                a[1].as_u64()? as usize,
                &failed
            )))
        }
        "attempt_gate" => {
            let mut g = logic::AttemptGate::default();
            let out: Vec<Value> = strs(&a[0])
                .iter()
                .map(|op| match op.as_str() {
                    "begin" => json!(g.begin()),
                    "claim" => json!(g.claim_failure()),
                    is => json!(g.is_current(is[2..].parse().unwrap_or(0))),
                })
                .collect();
            Some(json!(out))
        }
        _ => panic!("unknown fn {f}"),
    });
}

#[test]
fn launch_batcher_matches_python() {
    check("launchbatch", |_, a| {
        let mut b = logic::LaunchBatcher::new(a[0].as_f64()?);
        let out: Vec<Value> = a[1]
            .as_array()?
            .iter()
            .map(|step| {
                let (paths, now) = (strs(&step[1]), step[2].as_f64().unwrap_or(0.0));
                if step[0] == "start" {
                    b.start(&paths, now);
                    Value::Null
                } else {
                    json!(b.add(&paths, now))
                }
            })
            .collect();
        Some(json!(out))
    });
}

#[test]
fn clicks_match_python() {
    check("clicks", |f, a| match f {
        "click_detector" => {
            let mut d = logic::ClickDetector::new(a[0].as_f64()?);
            let out: Vec<Value> = a[1]
                .as_array()?
                .iter()
                .map(|s| {
                    if s == "reset" {
                        d.reset();
                        return Value::Null;
                    }
                    let b = |i: usize| s[i].as_bool().unwrap_or(false);
                    match d.feed(s[0].as_f64().unwrap_or(0.0), b(1), b(2), b(3)) {
                        Some(logic::Click::Single) => json!("single"),
                        Some(logic::Click::Double) => json!("double"),
                        None => Value::Null,
                    }
                })
                .collect();
            Some(json!(out))
        }
        // ButtonClick (right button on the libVLC child window) has no
        // counterpart: egui sees right-clicks on the video directly.
        "button_click" => None,
        _ => panic!("unknown fn {f}"),
    });
}

#[test]
fn thumb_book_matches_python() {
    check("thumbindex", |_, a| {
        let mut book: ThumbBook<String> = ThumbBook::new(a[0].as_u64()? as usize);
        let out: Vec<Value> = a[1]
            .as_array()?
            .iter()
            .map(|op| {
                let (name, args) = (op[0].as_str().unwrap_or(""), &op[1]);
                let s = |i: usize| args[i].as_str().unwrap_or("").to_string();
                match name {
                    "reset_rows" => book.reset_rows(),
                    "add_row" => book.add_row(&s(0), args[1].as_u64().unwrap_or(0) as usize),
                    "get" => return json!(book.get(&s(0))),
                    "to_queue" => {
                        let ps = strs(&args[0]);
                        return json!(book.to_queue(ps.iter().map(String::as_str)));
                    }
                    "forget_queued" => book.forget_queued(),
                    "loaded" => book.loaded(&s(0), s(1)),
                    "load_failed" => book.load_failed(&s(0)),
                    "take_pending" => {
                        return json!(
                            book.take_pending()
                                .into_iter()
                                .map(|(r, p, i)| json!([r, p, i]))
                                .collect::<Vec<_>>()
                        );
                    }
                    other => panic!("unknown op {other}"),
                }
                Value::Null
            })
            .collect();
        Some(json!(out))
    });
}

#[test]
fn aspect_matches_python() {
    check("aspect", |f, a| match f {
        "parse_ratio" => Some(json!(
            aspect::parse_ratio(a[0].as_str()?).map(|(w, h)| vec![w, h])
        )),
        "format_ratio" => Some(json!(aspect::format_ratio(a[0].as_i64()?, a[1].as_i64()?))),
        "fit_rect" => {
            let r = aspect::fit_rect(
                a[0].as_i64()?,
                a[1].as_i64()?,
                a[2].as_i64()?,
                a[3].as_i64()?,
            );
            Some(json!([r.0, r.1, r.2, r.3]))
        }
        "aspect_roundtrip" => {
            let x = aspect::Aspect::from_setting(a[0].as_str()?);
            Some(json!([
                x.mode,
                x.w,
                x.h,
                x.active(),
                x.label(),
                x.to_setting()
            ]))
        }
        _ => panic!("unknown fn {f}"),
    });
}

#[test]
fn small_helpers_match_python() {
    check("misc", |f, a| match f {
        // a non-integer size cannot reach the Rust function (typed u64 sizes)
        "format_bytes" => a[0].as_i64().map(|n| json!(logic::format_bytes(n))),
        "is_tall_or_wide" => Some(json!(logic::is_tall_or_wide(
            a[0].as_i64()?,
            a[1].as_i64()?
        ))),
        "controls_for_kind" => {
            let c = logic::controls_for_kind(a[0].as_str()?);
            let mut m = json!({"seek": c.seek, "time": c.time, "volume": c.volume, "speed": c.speed,
                "loop": c.looping, "play": c.play, "zoom": c.zoom, "fit": c.fit, "rotate": c.rotate});
            if let Some(fill) = c.fill {
                m["fill"] = json!(fill);
            }
            Some(m)
        }
        "to_persian_digits" => Some(json!(i18n::to_persian_digits(a[0].as_str()?))),
        "fit_size" => {
            let r = logic::fit_size(
                a[0].as_i64()?,
                a[1].as_i64()?,
                a[2].as_f64()?,
                a[3].as_f64()?,
            );
            Some(json!([r.0, r.1]))
        }
        "strings" => {
            let (mut en, mut fa) = (serde_json::Map::new(), serde_json::Map::new());
            for (k, e, p) in i18n::STRINGS {
                en.insert(k.to_string(), json!(e));
                fa.insert(k.to_string(), json!(p));
            }
            Some(json!({"en": en, "fa": fa}))
        }
        _ => panic!("unknown fn {f}"),
    });
}
