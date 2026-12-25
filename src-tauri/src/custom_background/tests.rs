use super::*;

#[test]
fn detects_supported_magic_bytes() {
    assert_eq!(image_extension(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
    assert_eq!(image_extension(b"\xff\xd8\xffrest"), Some("jpg"));
    assert_eq!(image_extension(b"RIFF\0\0\0\0WEBPrest"), Some("webp"));
    assert_eq!(image_extension(b"GIF89a"), None);
}

#[test]
fn rejects_empty_and_invalid_image_data() {
    assert_eq!(decode_image(""), Err("The image is empty.".into()));
    assert_eq!(
        decode_image("data:image/png;base64,!!!!"),
        Err("The image data is not valid.".into())
    );
}

#[test]
fn rejects_encoded_data_over_the_limit_before_decoding() {
    let header = "data:image/png;base64,";
    let oversized = "A".repeat((MAX_BYTES / 3 + 1) * 4 + 1);
    assert_eq!(
        decode_image(&format!("{header}{oversized}")),
        Err("The image is larger than 25 MB.".into())
    );
}

#[test]
fn only_prefixed_files_in_the_app_dir_are_targets() {
    let dir = Path::new("C:/app");
    assert!(is_allowed_target(
        dir,
        Path::new("C:/app/break-background-1.png")
    ));
    assert!(!is_allowed_target(dir, Path::new("C:/app/settings.json")));
    assert!(!is_allowed_target(
        dir,
        Path::new("C:/other/break-background-1.png")
    ));
}

#[test]
fn manifest_defaults_to_the_current_schema() {
    let manifest = Manifest::default();
    assert_eq!(manifest.schema_version, SCHEMA_VERSION);
    assert!(manifest.order.is_empty());
}
