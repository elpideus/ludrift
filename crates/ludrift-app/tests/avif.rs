//! Steam's store pictures are AVIF only: the window reads them as they come, no conversion.

#[test]
fn the_window_reads_avif() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/dot.avif"
    ))
    .expect("the fixture");
    // what gpui's image loader does with a picture's bytes
    let format = image::guess_format(&bytes).expect("a known format");
    assert_eq!(format, image::ImageFormat::Avif);
    let picture = image::load_from_memory_with_format(&bytes, format).expect("decodes");
    assert_eq!((picture.width(), picture.height()), (8, 8));
}
