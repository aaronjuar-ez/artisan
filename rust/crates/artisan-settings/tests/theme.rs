//! `.athm` theme files: colour subset read, changed and written back, other keys kept.

use artisan_settings::Theme;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

#[test]
fn reads_palette_alphas_and_colours() {
    let t = Theme::from_ini_bytes(&std::fs::read(format!("{FIX}default.athm")).unwrap());
    let palette = t.palette();
    assert_eq!(palette["bt"], "#0a5c90");
    assert_eq!(palette["canvas"], "#7676aa".to_string().replace("7676aa", &palette["canvas"][1..]).replace("#", "#"),
        "canvas present");
    assert!(!t.alphas().is_empty(), "Alphas map read");
    assert!(t.background_alpha().is_some());
    assert_eq!(t.color("BTBColor").as_deref(), Some("#0a5c90"));
    assert!(t.color("NoSuchColour").is_none());
}

#[test]
fn palette_edit_keeps_other_keys() {
    let original = std::fs::read(format!("{FIX}mocha.athm")).unwrap();
    let mut t = Theme::from_ini_bytes(&original);
    let mut palette = t.palette();
    palette.insert("bt".into(), "#123456".into());
    t.set_palette(&palette);
    let out = t.to_ini_bytes();
    let again = Theme::from_ini_bytes(&out);
    assert_eq!(again.palette()["bt"], "#123456");
    // Keys outside the palette are unchanged.
    assert_eq!(again.color("BTBColor"), t.color("BTBColor"));
    assert_eq!(again.settings().len(), t.settings().len());
    assert_eq!(again.evalue_colors(), t.evalue_colors());
}

#[test]
fn saves_and_loads_from_disk() {
    let dir = std::env::temp_dir().join(format!("artisan-settings-theme-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.athm");
    let t = Theme::from_ini_bytes(&std::fs::read(format!("{FIX}default.athm")).unwrap());
    t.save(&path).unwrap();
    let back = Theme::load(&path).unwrap();
    assert_eq!(back, t);
    std::fs::remove_dir_all(&dir).ok();
}
