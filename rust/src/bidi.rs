//! Persian / mixed-direction text for egui.
//!
//! egui 0.37 shapes Arabic script (joined letters) but lays a line out left to
//! right in logical order, so a Persian sentence reads backwards and "Ctrl+O"
//! inside it comes out reversed. Here each line is split into its Unicode
//! bidi runs in VISUAL order (unicode-bidi, UAX #9) and every run becomes its
//! own LayoutJob section: egui shapes each section on its own, and an RTL
//! run (it starts with an Arabic letter) is shaped right-to-left.
// shortcut: no line wrapping inside RTL text (UI strings are short); a long
// RTL paragraph would need bidi per wrapped line.

use eframe::egui::{
    Color32, FontId, TextFormat,
    epaint::text::{ByteIndex, LayoutSection},
    text::LayoutJob,
};
use unicode_bidi::BidiInfo;

/// A LayoutJob that draws `text` in visual order.
pub fn job(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let fmt = TextFormat::simple(font, color);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            job.append("\n", 0.0, fmt.clone());
        }
        let info = BidiInfo::new(line, None);
        if !info.has_rtl() && !line.chars().any(arabic_digit) {
            job.append(line, 0.0, fmt.clone());
            continue;
        }
        for para in &info.paragraphs {
            let (levels, runs) = info.visual_runs(para, para.range.clone());
            for run in runs {
                let text = &line[run.clone()];
                // Persian digits are Arabic script, so egui would shape "۱۰۰" right-to-left
                // ("۰۰۱"); in a left-to-right run each one gets its own section.
                if levels[run.start].is_ltr() && text.chars().any(arabic_digit) {
                    for (i, c) in text.char_indices() {
                        push(&mut job, &text[i..i + c.len_utf8()], &fmt);
                    }
                } else {
                    push(&mut job, text, &fmt);
                }
            }
        }
    }
    job
}

fn arabic_digit(c: char) -> bool {
    matches!(c, '\u{660}'..='\u{669}' | '\u{6F0}'..='\u{6F9}')
}

/// One section, pushed by hand: append() would merge equal-format runs back into one.
fn push(job: &mut LayoutJob, text: &str, fmt: &TextFormat) {
    let start = job.text.len();
    job.text.push_str(text);
    job.sections.push(LayoutSection {
        leading_space: 0.0,
        byte_range: ByteIndex(start)..ByteIndex(job.text.len()),
        format: fmt.clone(),
    });
}

/// True when `text` starts (after neutrals) with a right-to-left letter.
pub fn is_rtl(text: &str) -> bool {
    BidiInfo::new(text, None)
        .paragraphs
        .first()
        .is_some_and(|p| p.level.is_rtl())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{FontData, FontDefinitions, FontFamily, epaint::text::Fonts};

    fn x_of(job: LayoutJob, ch: char) -> f32 {
        let mut defs = FontDefinitions::default();
        defs.font_data.insert(
            "vazir".into(),
            std::sync::Arc::new(FontData::from_static(include_bytes!(
                "../assets/Vazirmatn-Regular.ttf"
            ))),
        );
        defs.families
            .get_mut(&FontFamily::Proportional)
            .expect("family")
            .insert(0, "vazir".into());
        let mut fonts = Fonts::new(Default::default(), defs);
        let galley = fonts.with_pixels_per_point(1.0).layout_job(job);
        let row = &galley.rows[0].row;
        row.glyphs
            .iter()
            .find(|g| g.chr == ch)
            .map(|g| g.pos.x)
            .expect("glyph present")
    }

    #[test]
    fn persian_words_and_embedded_latin_read_in_visual_order() {
        let font = FontId::proportional(14.0);
        // "باز کردن Ctrl+O": the first Persian word must end up RIGHTMOST,
        // and the Latin run must keep its own left-to-right order.
        let text = "باز کردن Ctrl+O";
        let j = || job(text, font.clone(), Color32::WHITE);
        assert!(
            x_of(j(), 'ب') > x_of(j(), 'ک'),
            "first word is right of the second"
        );
        assert!(
            x_of(j(), 'ک') > x_of(j(), 'C'),
            "Latin sits left of the Persian words"
        );
        assert!(x_of(j(), 'C') < x_of(j(), 'O'), "Ctrl+O is not reversed");
        assert!(is_rtl(text) && !is_rtl("Open files"));
        // Persian digits keep their left-to-right order: "۱۲۰٪" is 120%
        let d = || job("۱۲۰٪", font.clone(), Color32::WHITE);
        assert!(x_of(d(), '۱') < x_of(d(), '۲') && x_of(d(), '۲') < x_of(d(), '۰'));
    }
}
