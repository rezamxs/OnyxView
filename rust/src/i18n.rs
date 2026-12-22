//! Bilingual UI strings, generated from `onyxview/i18n.py` (same keys, same text).
//! Persian ("fa") digits are used for UI numbers only, never for file names.

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Lang {
    En,
    Fa,
}

/// (key, English, Persian)
pub const STRINGS: &[(&str, &str, &str)] = &[
    ("appName", "OnyxView", "اونیکس‌ویو"),
    (
        "welcome",
        "Drop files or a folder here,\nor open files with Ctrl+O",
        "فایل‌ها یا یک پوشه را اینجا رها کنید،\nیا با Ctrl+O فایل باز کنید",
    ),
    ("openFile", "Open files", "باز کردن فایل‌ها"),
    ("openFolder", "Open folder", "باز کردن پوشه"),
    ("playlist", "Files", "فایل‌ها"),
    ("prev", "Previous", "قبلی"),
    ("next", "Next", "بعدی"),
    ("play", "Play", "پخش"),
    ("pause", "Pause", "توقف"),
    ("mute", "Mute", "بی‌صدا"),
    ("unmute", "Unmute", "با صدا"),
    ("loop", "Loop", "تکرار"),
    ("fullscreen", "Fullscreen", "تمام‌صفحه"),
    ("exitFullscreen", "Exit fullscreen", "خروج از تمام‌صفحه"),
    ("zoomIn", "Zoom in", "بزرگ‌نمایی"),
    ("zoomOut", "Zoom out", "کوچک‌نمایی"),
    ("zoomFit", "Fit to window", "اندازه مناسب پنجره"),
    ("fitWidth", "Fit to width", "اندازه مناسب عرض"),
    ("fit100", "Actual size (100%)", "اندازه واقعی (۱۰۰٪)"),
    (
        "fillMode",
        "Fill the window (crop the edges)",
        "پر کردن پنجره (برش لبه‌ها)",
    ),
    (
        "fitMode",
        "Fit in window (letterbox)",
        "جا شدن در پنجره (نوار سیاه)",
    ),
    ("rotate", "Rotate 90°", "چرخش ۹۰ درجه"),
    ("kindImage", "Image", "عکس"),
    ("kindVideo", "Video", "ویدیو"),
    ("kindAudio", "Audio", "صوت"),
    ("kindAnimated", "GIF", "GIF"),
    ("language", "فارسی", "English"),
    (
        "autoHide",
        "Auto-hide controls",
        "پنهان کردن خودکار کنترل‌ها",
    ),
    ("tbOpen", "Open", "باز کردن"),
    ("tbFolder", "Folder", "پوشه"),
    ("tbFiles", "Files", "فایل‌ها"),
    ("tbZoomIn", "Zoom in", "بزرگ‌نمایی"),
    ("tbZoomOut", "Zoom out", "کوچک‌نمایی"),
    ("tbFit", "Fit", "اندازه پنجره"),
    ("tbFitWidth", "Fit width", "اندازه عرض"),
    ("tb1to1", "1:1", "۱:۱"),
    ("tbRotate", "Rotate", "چرخش"),
    ("tbAutoHide", "Auto-hide", "مخفی خودکار"),
    ("tbBar", "Controls", "نوار پایین"),
    ("hidePlaylist", "Hide list", "پنهان کردن فهرست"),
    (
        "skipped",
        "{n} unsupported file(s) skipped",
        "{n} فایل پشتیبانی‌نشده رد شد",
    ),
    (
        "corrupt",
        "Could not open {name} — moved to the next file",
        "«{name}» باز نشد — رفتیم سراغ فایل بعدی",
    ),
    ("cantPlay", "Can't play {name}", "«{name}» پخش نشد"),
    (
        "noMedia",
        "No supported media in the selection",
        "در انتخاب شما هیچ فایل رسانه‌ای پشتیبانی‌شده‌ای نبود",
    ),
    (
        "allFailed",
        "None of the selected files could be opened",
        "هیچ‌کدام از فایل‌های انتخاب‌شده باز نشدند",
    ),
    ("unknownTime", "--:--", "--:--"),
    (
        "bottomBar",
        "Show / hide the bottom control bar",
        "نمایش / پنهان کردن نوار پایین",
    ),
    ("ratioAuto", "Auto (original shape)", "خودکار (شکل اصلی)"),
    ("ratioStretch", "Stretch to ratio", "کشیدن تصویر به نسبت"),
    ("ratioCrop", "Crop to ratio", "برش تصویر به نسبت"),
    ("ratioCanvas", "Frame with ratio", "قاب با نسبت"),
    ("ratioCustom", "Custom…", "تنظیم دستی…"),
    (
        "ratioRemember",
        "Keep for the next videos",
        "حفظ برای ویدیوهای بعدی",
    ),
    (
        "ratioNeedsVlc",
        "Ratio options need the VLC engine",
        "گزینه‌های نسبت تصویر به موتور VLC نیاز دارن",
    ),
    ("ratioDlgTitle", "Custom ratio", "نسبت دلخواه"),
    (
        "ratioDlgHint",
        "Width:Height — e.g. 16:9, 21:9, 1.85 or 1080x1920",
        "عرض:ارتفاع — مثل 16:9 یا 21:9 یا 1.85 یا 1080x1920",
    ),
    ("ratioDlgInvalid", "Not a valid ratio", "نسبت معتبر نیست"),
    ("ratioApply", "Apply", "اعمال"),
    ("ratioCancel", "Cancel", "انصراف"),
    ("ratioReset", "Original shape", "شکل اصلی"),
    ("modeStretch", "Stretch", "کشیده"),
    ("modeCrop", "Crop", "برش"),
    ("modeCanvas", "Frame", "قاب"),
];

/// Strings only the Rust app has (STRINGS stays identical to the Python app).
pub const RUST_STRINGS: &[(&str, &str, &str)] = &[
    ("settings", "Settings", "تنظیمات"),
    (
        "videoInApp",
        "Draw video inside the app (compatibility)",
        "نمایش ویدیو درون برنامه (حالت سازگاری)",
    ),
    ("tbSettings", "Settings", "تنظیمات"),
    ("audioTrack", "Audio track", "صدای فیلم"),
    ("subtitles", "Subtitles", "زیرنویس"),
    ("subOff", "Off", "خاموش"),
    ("subLoad", "Load subtitle file…", "باز کردن فایل زیرنویس…"),
    (
        "subDelay",
        "Subtitle delay: {ms} ms",
        "تأخیر زیرنویس: {ms} میلی‌ثانیه",
    ),
    ("subNone", "No subtitles", "زیرنویسی نیست"),
    ("audioNone", "No other audio track", "صدای دیگری نیست"),
    ("trackNow", "{kind}: {name}", "{kind}: {name}"),
    ("resumedAt", "Resumed at {time}", "ادامه از {time}"),
    (
        "hwDecode",
        "Hardware video decoding",
        "رمزگشایی سخت‌افزاری ویدیو",
    ),
    (
        "lightMode",
        "Light mode for slow PCs",
        "حالت سبک برای سیستم‌های کند",
    ),
    ("lightAuto", "Auto", "خودکار"),
    ("lightAlways", "Always", "همیشه"),
    ("lightOff", "Off", "خاموش"),
    (
        "lightOn",
        "This PC drops frames: switched to light mode for this session",
        "این سیستم فریم جا می‌اندازد: تا پایان این اجرا حالت سبک روشن شد",
    ),
    ("close", "Close", "بستن"),
    ("more", "More", "بیشتر"),
    ("speed", "Speed", "سرعت"),
    ("volume", "Volume", "بلندی صدا"),
    (
        "heifMissing",
        "HEIC/AVIF not supported (missing libheif / libde265 DLLs)",
        "پشتیبانی از HEIC/AVIF در دسترس نیست (DLLهای libheif / libde265 یافت نشدند)",
    ),
];

/// The string for `key`; the key itself if it is unknown (never panics).
pub fn tr(lang: Lang, key: &str) -> &str {
    STRINGS
        .iter()
        .chain(RUST_STRINGS)
        .find(|(k, _, _)| *k == key)
        .map(|(_, en, fa)| if lang == Lang::Fa { *fa } else { *en })
        .unwrap_or(key)
}

pub fn to_persian_digits(s: &str) -> String {
    s.chars()
        .map(|c| {
            c.to_digit(10)
                .filter(|_| c.is_ascii_digit())
                .map_or(c, |d| char::from_u32(0x6F0 + d).unwrap_or(c))
        })
        .collect()
}

/// UI numbers (time, %, counters) in the current language's digits.
pub fn digits(lang: Lang, s: &str) -> String {
    if lang == Lang::Fa {
        to_persian_digits(s)
    } else {
        s.to_string()
    }
}
