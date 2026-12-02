//! The app icon ships every size Windows asks for (taskbar 16-32 px at
//! 100-200 % scaling, Explorer views up to 256 px).

#[test]
fn icon_has_every_size() {
    let ico = include_bytes!("../assets/icon.ico");
    // ICONDIR: reserved, type 1 = icon, count; then 16-byte entries (0 = 256 px)
    assert_eq!(&ico[..4], &[0, 0, 1, 0]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut sizes: Vec<u32> = (0..count)
        .map(|i| match ico[6 + i * 16] {
            0 => 256,
            w => w as u32,
        })
        .collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [16, 24, 32, 48, 64, 128, 256]);
    // the window icon is the same mark at 256 px
    let png = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("icon.png");
    assert_eq!((png.width(), png.height()), (256, 256));
}
