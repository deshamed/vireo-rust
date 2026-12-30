//! The package of the Microsoft Store: its manifest and pictures. `make_msix.ps1` needs Windows;
//! these mistakes show on every system.

use std::path::Path;

use vireo::branding;

const MANIFEST: &str = include_str!("../packaging/windows/AppxManifest.xml");

#[test]
fn the_identity_is_the_one_of_partner_center() {
    for text in [
        r#"Name="AbstraktAgencia.Vireo""#,
        r#"Publisher="CN=306DA842-4463-4E3F-B513-76E8239B2EFC""#,
        "<PublisherDisplayName>Abstrakt Agencia</PublisherDisplayName>",
        &format!("<DisplayName>{}</DisplayName>", branding::APP_NAME),
        r#"<rescap:Capability Name="runFullTrust" />"#,
        r#"<uap3:Protocol Name="http" "#,
        r#"<uap3:Protocol Name="https" "#,
    ] {
        assert!(MANIFEST.contains(text), "missing in the manifest: {text}");
    }
}

#[test]
fn each_language_of_the_browser_is_listed() {
    for (code, _) in vireo::i18n::available_languages() {
        assert!(MANIFEST.contains(&format!("<Resource Language=\"{code}")), "{code}");
    }
}

#[test]
fn every_picture_has_its_sizes() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/windows/Assets");
    let size = |name: &str| image::image_dimensions(folder.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let logos = [
        ("StoreLogo", 50, 50),
        ("Square44x44Logo", 44, 44),
        ("Square71x71Logo", 71, 71),
        ("Square150x150Logo", 150, 150),
        ("Wide310x150Logo", 310, 150),
        ("Square310x310Logo", 310, 310),
    ];
    assert_eq!(MANIFEST.matches("Assets\\").count(), logos.len());
    for (logo, width, height) in logos {
        assert!(MANIFEST.contains(&format!("Assets\\{logo}.png")), "{logo}");
        for scale in [100, 125, 150, 200, 400] {
            let scaled = |side: u32| (side * scale + 50) / 100;
            assert_eq!(size(&format!("{logo}.scale-{scale}.png")), (scaled(width), scaled(height)), "{logo} {scale}");
        }
    }
    // The taskbar and the Start menu use these, without a plate behind them.
    for side in [16, 24, 32, 48, 256] {
        for form in ["", "_altform-unplated", "_altform-lightunplated"] {
            assert_eq!(size(&format!("Square44x44Logo.targetsize-{side}{form}.png")), (side, side));
        }
    }
}

#[test]
fn every_tile_shows_the_vireo_logo() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/windows/Assets");
    let wide_blue = [21u8, 77, 147, 255];
    let mut count = 0;
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let picture = image::open(&path).unwrap_or_else(|e| panic!("{name}: {e}")).to_rgba8();
        let corner = picture.get_pixel(0, 0).0;
        if name.starts_with("Wide310x150Logo") {
            assert_eq!(corner, wide_blue, "{name}: the wide tile keeps the blue of the manifest");
        } else {
            assert!(corner[0] < 20 && corner[1] < 20 && corner[2] < 20 && corner[3] == 255, "{name}: dark tile corner");
        }
        let has_white = picture.pixels().any(|p| p.0[0] > 240 && p.0[1] > 240 && p.0[2] > 240 && p.0[3] > 0);
        assert!(has_white, "{name}: white bird");
        count += 1;
    }
    assert_eq!(count, 45, "all Store pictures were checked");
}
