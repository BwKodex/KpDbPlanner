//! Seams: `color::parse` and friends, `Session::layout()` (resolved
//! colours and diagnostics), the colour commands, and Project validation.

use kpdb_core::color::{self, Rgb};

#[test]
fn parses_palette_hex_and_hsl() {
    assert_eq!(color::parse("blue").unwrap().to_hex(), "#3b82f6");
    assert_eq!(color::parse("Teal").unwrap().to_hex(), "#14b8a6");
    assert_eq!(color::parse("#FF8000").unwrap(), Rgb(255, 128, 0));
    assert_eq!(color::parse("hsl(0, 100%, 50%)").unwrap(), Rgb(255, 0, 0));
    assert_eq!(
        color::parse("hsl(120deg 100% 25%)").unwrap(),
        Rgb(0, 128, 0)
    );
}

#[test]
fn rejects_invalid_colours() {
    for bad in [
        "",
        "bluish",
        "#fff",
        "#12345g",
        "ff8000",
        "hsl(1,2)",
        "hsl(0, 101%, 50%)",
        "rgb(1,2,3)",
    ] {
        assert!(color::parse(bad).is_err(), "{bad:?} should be invalid");
    }
}
