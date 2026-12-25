use pdf_core::error::PdfError;
use pdf_core::num::*;

fn same(a: Num, b: Num) -> bool {
    a.int == b.int && a.v.to_bits() == b.v.to_bits()
}

#[track_caller]
fn assert_same(a: Num, b: Num) {
    assert!(same(a, b), "{a:?} != {b:?}");
}

#[test]
fn int_survives_everything_but_true_division() {
    let (six, two) = (Num::int(6), Num::int(2));
    assert_same(six + two, Num::int(8));
    assert_same(six - two, Num::int(4));
    assert_same(six * two, Num::int(12));
    assert_same(six / two, Num::float(3.0));
    assert_same(-six, Num::int(-6));
    assert_same(six + Num::float(2.0), Num::float(8.0));
    assert_same(Num::float(2.0) * six, Num::float(12.0));
}

#[test]
fn only_floats_have_negative_zero() {
    assert_same(-Num::ZERO, Num::ZERO);
    assert_same(Num::ZERO * Num::int(-5), Num::ZERO);
    assert_same(-Num::float(0.0), Num::float(-0.0));
    assert_same(Num::ZERO * Num::float(-5.0), Num::float(-0.0));
    assert_same(Num::ZERO + Num::float(-0.0), Num::float(0.0));
}

#[test]
fn min_max_keep_the_first_argument_on_ties_and_nan() {
    let (int, float, nan) = (Num::ONE, Num::float(1.0), Num::float(f64::NAN));
    for f in [Num::min, Num::max] {
        assert_same(f(int, float), int);
        assert_same(f(float, int), float);
        assert_same(f(int, nan), int);
        assert!(f(nan, int).v.is_nan());
    }
    assert_same(Num::float(0.0).min(Num::float(-0.0)), Num::float(0.0));
}

#[test]
fn comparison_ignores_the_type() {
    assert_eq!(Num::ONE, Num::float(1.0));
    assert!(Num::ONE < Num::float(1.5));
    assert_ne!(Num::float(f64::NAN), Num::float(f64::NAN));
}

#[test]
fn ints_stop_at_2_pow_53() {
    let limit = 1i64 << 53;
    assert_same(Num::from_i64(limit - 1).unwrap(), Num { v: 9_007_199_254_740_991.0, int: true });
    for v in [limit, limit + 1, -limit, i64::MAX, i64::MIN] {
        assert!(matches!(Num::from_i64(v), Err(PdfError::Unsupported(_))), "{v}");
    }
    assert!(Num::float(1e300).check().is_ok());
}

#[test]
fn matrices() {
    let m = [2, 0, 0, 3, 10, 20].map(Num::int);
    for (a, b) in mult_matrix(&m, &MATRIX_IDENTITY).into_iter().zip(m) {
        assert_same(a, b);
    }
    let flipped = [Num::float(-1.0), Num::ZERO, Num::ZERO, Num::ONE, Num::ZERO, Num::ZERO];
    let rect = apply_matrix_rect(&flipped, &[1, 2, 3, 4].map(Num::int));
    let want = [Num::float(-3.0), Num::int(2), Num::float(-1.0), Num::int(4)];
    for (a, b) in rect.into_iter().zip(want) {
        assert_same(a, b);
    }
    let (x, y) = apply_matrix_norm(&m, (Num::ONE, Num::ONE));
    assert_same(x, Num::int(2));
    assert_same(y, Num::int(3));
    let moved = translate_matrix(&m, (Num::ONE, Num::float(1.0)));
    assert_same(moved[4], Num::float(12.0));
    assert_same(moved[5], Num::float(23.0));
}
