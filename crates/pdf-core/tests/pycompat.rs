//! Pinned cases; tests/diff/pycompat.py is the exhaustive comparison with CPython.
use pdf_core::num::Num;
use pdf_core::pycompat::*;

fn f(v: f64) -> Num {
    Num::float(v)
}

#[test]
fn repr_of_numbers() {
    for (v, want) in [
        (0.0, "0.0"),
        (-0.0, "-0.0"),
        (1e-4, "0.0001"),
        (9.999e-5, "9.999e-05"),
        (9999999999999998.0, "9999999999999998.0"),
        (1e16, "1e+16"),
        (1.5e300, "1.5e+300"),
        (5e-324, "5e-324"),
        (123.25, "123.25"),
        (f64::NEG_INFINITY, "-inf"),
        (-f64::NAN, "nan"),
        // Shortest-digit ties, where std's `{}` ends in 3.
        (13.157363891601562, "13.157363891601562"),
        (2f64.powi(-25), "2.9802322387695312e-08"),
    ] {
        assert_eq!(repr_num(f(v)), want);
    }
    assert_eq!(repr_num(Num::int(-7)), "-7");
}

#[test]
fn fixed_rounds_exact_ties_to_even() {
    assert_eq!(format_fixed(f(0.125), 2), "0.12");
    assert_eq!(format_fixed(f(0.375), 2), "0.38");
    assert_eq!(format_fixed(f(2.5), 0), "2");
    assert_eq!(format_fixed(f(-0.0001), 3), "-0.000");
    assert_eq!(format_fixed(Num::int(12), 3), "12.000");
    assert_eq!(format_fixed(f(1e22), 1), "10000000000000000000000.0");
    assert_eq!(format_fixed(f(f64::NAN), 3), "nan");
    assert_eq!(format_fixed(f(0.5), 70_000).len(), 70_002);
}

#[test]
fn rounding_never_yields_negative_zero() {
    assert_eq!(round_half_even(2.5), 2.0);
    assert_eq!(round_half_even(-1.5), -2.0);
    assert!(round_half_even(-0.3).is_sign_positive());
}

#[test]
fn float_of_bytes() {
    assert_eq!(parse_float(b" \x0b-1_0.5\n"), Some(-10.5));
    assert_eq!(parse_float(b"1e999"), Some(f64::INFINITY));
    assert_eq!(parse_float(b".5"), Some(0.5));
    for bad in ["", " ", ".", "1_", "_1", "1__0", "1_.5", "1e", "1\0", "1\x1c", "0x1", "1.2.3", "--1"] {
        assert_eq!(parse_float(bad.as_bytes()), None, "{bad:?}");
    }
    let long = format!("0.{}15e700001", "0".repeat(700_000));
    assert_eq!(parse_float(long.as_bytes()), Some(1.5));
}

#[test]
fn text() {
    assert!(isspace("\x1c\u{3000} \n"));
    assert!(!isspace(""));
    assert!(!is_py_space('\u{200b}'));
    assert_eq!(strip("\u{a0}a b\x1f"), "a b");
    assert_eq!(repr_str("it's"), "\"it's\"");
    assert_eq!(repr_str("'\"\\\n"), r#"'\'"\\\n'"#);
    assert_eq!(repr_str("é\u{ad}\u{200b}\u{f0000}"), r"'é\xad\u200b\U000f0000'");
    assert_eq!(repr_bytes(b"a'\x00\x7f\xff\t"), r#"b"a'\x00\x7f\xff\t""#);
}

#[test]
fn sums_by_version() {
    let tenths = [0.1, 0.2, 0.3].map(f);
    assert_eq!(py_sum(tenths.into_iter(), true).v, 0.6);
    assert_eq!(py_sum(tenths.into_iter(), false).v, 0.6000000000000001);

    let mixed = [f(1e16), Num::ONE, f(1.0), f(-1e16)];
    let sum = |mode| py_sum_as(mixed.into_iter(), mode).v;
    assert_eq!(sum(SumMode::for_minor(11)), 0.0);
    assert_eq!(sum(SumMode::for_minor(12)), 1.0);
    assert_eq!(sum(SumMode::for_minor(14)), 2.0);

    let empty = py_sum(std::iter::empty(), true);
    assert!(empty.int && empty.v == 0.0);
    let ints = py_sum([Num::int(2), Num::int(3)].into_iter(), true);
    assert!(ints.int && ints.v == 5.0);
    assert!(py_sum([f(-0.0)].into_iter(), true).v.is_sign_positive());
}
