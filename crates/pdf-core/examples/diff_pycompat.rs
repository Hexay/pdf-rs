//! Differential-test driver, see tests/diff/pycompat.py. One request per stdin line, one reply each.
//! Numbers travel as `i<decimal>` or `f<hex bits>`, text and bytes as hex.
use pdf_core::num::{self, Num};
use pdf_core::pycompat as py;
use std::io::{BufRead, Write};

fn num(s: &str) -> Num {
    let (kind, rest) = s.split_at(1);
    match kind {
        "i" => Num { v: rest.parse::<i64>().unwrap() as f64, int: true },
        _ => Num::float(f64::from_bits(u64::from_str_radix(rest, 16).unwrap())),
    }
}

fn show(n: Num) -> String {
    match n {
        Num { v, int: true } if v == 0.0 && v.is_sign_negative() => "i-0".into(),
        Num { v, int: true } => format!("i{}", v as i128),
        Num { v, .. } if v.is_nan() => "fnan".into(),
        Num { v, .. } => format!("f{:016x}", v.to_bits()),
    }
}

fn show_all(ns: &[Num]) -> String {
    ns.iter().map(|&n| show(n)).collect::<Vec<_>>().join(" ")
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn text(s: Option<&&str>) -> String {
    String::from_utf8(unhex(s.unwrap_or(&""))).unwrap()
}

fn binary(op: &str, a: Num, b: Num) -> String {
    show(match op {
        "add" => a + b,
        "sub" => a - b,
        "mul" => a * b,
        "div" => a / b,
        "min" => a.min(b),
        "max" => a.max(b),
        "neg" => -a,
        "abs" => a.abs(),
        "cmp" => return format!("{} {} {} {} {}", a < b, a <= b, a == b, a >= b, a > b),
        _ => panic!("{op}"),
    })
}

fn reply(line: &str) -> String {
    let args: Vec<&str> = line.split(' ').collect();
    let nums = |from: usize| args[from..].iter().map(|s| num(s)).collect::<Vec<_>>();
    match args[0] {
        "repr" => py::repr_num(num(args[1])),
        "fixed" => py::format_fixed(num(args[2]), args[1].parse().unwrap()),
        "round" => show(Num::float(py::round_half_even(num(args[1]).v))),
        "float" => py::parse_float(&unhex(args.get(1).unwrap_or(&"")))
            .map_or("ValueError".into(), |v| format!("{:016x}", v.to_bits())),
        "bytes" => py::repr_bytes(&unhex(args.get(1).unwrap_or(&""))),
        "str" => hex(py::repr_str(&text(args.get(1))).as_bytes()),
        "strip" => {
            let s = text(args.get(1));
            format!("{} {}", py::isspace(&s), hex(py::strip(&s).as_bytes()))
        }
        "sum" => {
            let mode = py::SumMode::for_minor(args[1].parse().unwrap());
            let result = py::py_sum_as(nums(2).into_iter(), mode);
            if mode != py::SumMode::CompensateAll {
                let flag = mode == py::SumMode::CompensateFloats;
                assert_eq!(show(result), show(py::py_sum(nums(2).into_iter(), flag)));
            }
            result.check().map_or("Unsupported".into(), show)
        }
        "check" => {
            let made = Num::from_i64(args[1].parse().unwrap());
            made.map_or("Unsupported".into(), show)
        }
        "matrix" => {
            let v = nums(1);
            let (m, n) = (v[..6].try_into().unwrap(), v[6..12].try_into().unwrap());
            let p = (v[6], v[7]);
            let (a, b) = num::apply_matrix_pt(&m, p);
            let (c, d) = num::apply_matrix_norm(&m, p);
            [
                show_all(&num::mult_matrix(&m, &n)),
                show_all(&num::translate_matrix(&m, p)),
                show_all(&[a, b, c, d]),
                show_all(&num::apply_matrix_rect(&m, v[6..10].try_into().unwrap())),
            ]
            .join(" ")
        }
        op => binary(op, num(args[1]), num(args[2])),
    }
}

fn main() {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        writeln!(out, "{}", reply(line.unwrap().trim_end())).unwrap();
    }
}
