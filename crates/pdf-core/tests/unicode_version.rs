use pdf_core::pycompat::{UNICODE_VERSION, set_unicode_version, try_repr_str};

#[test]
fn other_unicode_tables_refuse_non_ascii_repr() {
    assert_eq!(try_repr_str("é").unwrap(), "'é'");
    set_unicode_version("16.0.0");
    assert!(try_repr_str("é").is_err());
    assert_eq!(try_repr_str("a\n").unwrap(), r"'a\n'");
    set_unicode_version(UNICODE_VERSION);
    assert!(try_repr_str("é").is_ok());
}
