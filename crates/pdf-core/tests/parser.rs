//! Quirks of the original that are easy to "fix" by accident. The exhaustive comparison is
//! tests/diff/parser.py.
use pdf_core::error::PdfError;
use pdf_core::object::Obj;
use pdf_core::parser::{ContentParser, Lexer, ObjectParser, Operator, Piece, Token};

fn show(obj: &Obj) -> String {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    match obj {
        Obj::Int(i) => i.to_string(),
        Obj::Real(r) => format!("{r:?}"),
        Obj::Str(s) => format!("({})", text(s)),
        Obj::Keyword(k) => text(k),
        Obj::Stream(s) => format!("<{}>", text(&s.raw)),
        other => format!("{other:?}"),
    }
}

fn content(streams: &[&[u8]]) -> Vec<String> {
    let mut parser = ContentParser::new(streams.iter().map(|&s| s.into()).collect());
    std::iter::from_fn(|| parser.next_object().unwrap()).map(|o| show(&o)).collect()
}

#[test]
fn numbers() {
    assert_eq!(content(&[b"--5 5-3 1.2.3 - . 5. +.5 1e5 "]), [
        "-5", "5", "-3", "1.2", "0.3", "5.0", "0.5", "1", "e5"
    ]);
}

#[test]
fn stream_change_ends_only_started_tokens() {
    assert_eq!(content(&[b"12", b"34 Q"]), ["12", "34", "Q"]);
    assert_eq!(content(&[b"(ab", b"c)"]), ["(ab\nc)"]);
    assert_eq!(content(&[b"(", b"c)"]), ["(c)"]);
}

#[test]
fn inline_images() {
    assert_eq!(content(&[b"BI /W 1 ID ab\n\nEI Q"]), ["<ab>", "EI", "Q"]);
    assert_eq!(content(&[b"BI /F /A85 ID ab~>\nEI Q"]), ["<ab~>>", "EI", "Q"]);
    // The first E starts a match that the second one breaks.
    assert!(content(&[b"BI /W 1 ID abEEI Q"]).is_empty());
}

#[test]
fn escaped_crlf_across_a_buffer_edge_keeps_the_lf() {
    let string = |pad: usize| {
        let data = [&b" ".repeat(pad)[..], b"(a\\\r\nb) "].concat();
        match Lexer::new(&data, 0).next_token().unwrap() {
            Some((_, Token::Obj(obj))) => show(&obj),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(string(4091), "(ab)");
    assert_eq!(string(4092), "(a\nb)");
    assert_eq!(string(4093), "(ab)");
}

#[test]
fn unterminated_last_line_is_lost() {
    let mut lexer = Lexer::new(b"a\rb\r\nc\r", 0);
    assert_eq!(lexer.next_line().unwrap(), Some((0, &b"a\r"[..])));
    assert_eq!(lexer.next_line().unwrap(), Some((2, &b"b\r\n"[..])));
    assert_eq!(lexer.next_line().unwrap(), None);
}

#[test]
fn leftover_objects_stay_on_the_stack() {
    let mut parser = ObjectParser::new(b"trailer 5 0 R ", 0, false);
    assert!(parser.lexer.next_token().unwrap().is_some());
    assert!(parser.next_object(None).unwrap().is_none());
    assert!(matches!(parser.stack.pop(1).next(), Some((_, Obj::Ref(5)))));
}

#[test]
fn deep_nesting_is_refused() {
    let data = [b"[".repeat(100_000), b"]".repeat(100_000)].concat();
    let mut parser = ContentParser::new(vec![data.into()]);
    assert!(matches!(parser.next_object(), Err(PdfError::Unsupported(_))));
}

fn piece(o: &Obj) -> Option<String> {
    match o {
        Obj::Int(i) => Some(format!("{:?}", *i as f64)),
        Obj::Real(r) => Some(format!("{r:?}")),
        Obj::Str(s) => Some(format!("{:?}", &s[..])),
        _ => None,
    }
}

/// Logs an operator after its operands. Tj and TJ look the same whether they came as `Show` or not.
fn log(out: &mut Vec<String>, args: &mut Vec<Obj>, word: &[u8]) {
    let shown = match (word, args.last()) {
        (b"Tj", Some(string @ Obj::Str(_))) => piece(string),
        (b"TJ", Some(Obj::Array(a))) => {
            a.iter().map(piece).collect::<Option<Vec<_>>>().map(|p| p.join(" "))
        }
        _ => None,
    };
    if shown.is_some() {
        args.pop();
    }
    out.extend(args.drain(..).map(|o| show(&o)));
    out.push(shown.map_or(String::from_utf8_lossy(word).into(), |s| format!("show {s}")));
}

fn by_operator(streams: &[&[u8]]) -> Vec<String> {
    let mut parser = ContentParser::new(streams.iter().map(|&s| s.into()).collect());
    let (mut out, mut args) = (Vec::new(), Vec::new());
    let end = loop {
        match parser.next_operator(&mut args) {
            Ok(Some(Operator::Word(word))) => log(&mut out, &mut args, word),
            Ok(Some(Operator::Owned(word))) => log(&mut out, &mut args, &word),
            Ok(Some(Operator::Show(pieces))) => {
                let pieces = pieces.iter().map(|p| match p {
                    Piece::Num(n) => format!("{n:?}"),
                    Piece::Str(s) => format!("{s:?}"),
                });
                let shown = pieces.collect::<Vec<_>>().join(" ");
                out.extend(args.drain(..).map(|o| show(&o)));
                out.push(format!("show {shown}"));
            }
            Ok(None) => break "end".to_owned(),
            Err(e) => break format!("{e:?}"),
        }
    };
    log(&mut out, &mut args, end.as_bytes());
    out
}

fn by_object(streams: &[&[u8]]) -> Vec<String> {
    let mut parser = ContentParser::new(streams.iter().map(|&s| s.into()).collect());
    let (mut out, mut args) = (Vec::new(), Vec::new());
    let end = loop {
        match parser.next_object() {
            Ok(Some(Obj::Keyword(word))) => log(&mut out, &mut args, &word),
            Ok(Some(obj)) => args.push(obj),
            Ok(None) => break "end".to_owned(),
            Err(e) => break format!("{e:?}"),
        }
    };
    log(&mut out, &mut args, end.as_bytes());
    out
}

#[test]
fn next_operator_reads_what_next_object_does() {
    const TOKENS: [&[u8]; 40] = [
        b"(ab)", b"(a(b)\\)c)", b"(\\101\\9\\\r\nx)", b"(\\777)", b"<41 4>", b"<414>", b"<4x>", b"<>", b"()",
        b"[", b"]", b"Tj", b"TJ", b"Tj", b"TJ", b"Tj(", b"TJx", b"-12", b"+.5", b"3.25", b"-", b"--5",
        b"99999999999999999999", b"/N", b"/N#41", b"/", b"<<", b">>", b">", b"true", b"%c\n", b"\0", b"{", b"}",
        b"T*", b"'", b"BI", b"ID", b"EI ", b"Q",
    ];
    let mut state = 88_172_645_463_325_252u64;
    let mut below = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let mut shows = 0;
    for _ in 0..60_000 {
        let mut streams = vec![Vec::new(); 1 + below(2)];
        for stream in &mut streams {
            for _ in 0..below(9) {
                if below(3) == 0 {
                    stream.extend_from_slice([&b"[(a)-3<42>]TJ "[..], b"(xy) Tj ", b"[]TJ\n"][below(3)]);
                }
                stream.extend_from_slice(TOKENS[below(TOKENS.len())]);
                stream.extend_from_slice([&b" "[..], b"", b"\r\n"][below(3)]);
            }
        }
        let streams: Vec<&[u8]> = streams.iter().map(|s| &s[..]).collect();
        let ops = by_operator(&streams);
        shows += ops.iter().filter(|op| op.starts_with("show")).count();
        assert_eq!(ops, by_object(&streams), "{streams:?}");
    }
    assert!(shows > 10_000, "{shows}");
}
