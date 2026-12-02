//! Random lines through the parsers of protocol 3 (base) and 4 (head):
//! what 3 reads, 4 reads the same; what 4 reads and 3 does not is only
//! the tolerance the docs give; a line 4 reads reads back as written.

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[(self.next() % xs.len() as u64) as usize]
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

const REQ_VERBS: &[&str] = &[
    "cuts", "publish", "progress", "withdraw", "look", "retire", "read", "volume", "write",
    "Read", "",
];
const ANS_VERBS: &[&str] = &[
    "cuts", "accepted", "pending", "done", "expired", "withdrawn", "unknown", "absent", "snap",
    "unreadable", "retired", "gone", "data", "volume", "finished",
];
const KEYS: &[&str] = &[
    "attachment", "state", "count", "group", "opens", "rewound", "commit", "number",
    "manifest-len", "manifest-hash", "why", "len", "id", "size", "block", "uploads", "base",
    "off", "name", "cut", "expiry", "manifest", "later", "x", "", "LEN",
];
const CODES: &[&str] = &[
    "name", "attachment", "state", "manifest", "expiry", "asked", "busy", "taken", "stopped",
    "rewound", "version", "malformed", "peer", "no-upload", "ended", "no-answer", "store",
    "other", "range", "disk", "unrecognized", "quota", "", "a=b", "Range",
];

fn value(rng: &mut Rng) -> String {
    let h16 = "a1".repeat(16);
    let h32 = "0f".repeat(32);
    let opts: Vec<String> = vec![
        h16.clone(),
        h32.clone(),
        "A1".repeat(16),
        "a1".repeat(15),
        "none".into(),
        "itself".into(),
        "rewind".into(),
        "yes".into(),
        "no".into(),
        "0".into(),
        "7".into(),
        "4096".into(),
        "8192".into(),
        "1048576".into(),
        "1052672".into(),
        "18446744073709547520".into(),
        "18446744073709551615".into(),
        "18446744073709551616".into(),
        "4294967296".into(),
        "-1".into(),
        "+7".into(),
        "no-row".into(),
        "version".into(),
        "length".into(),
        "other-commit".into(),
        "t".into(),
        "pool-7.b_c".into(),
        "".into(),
        "a=b".into(),
    ];
    opts[(rng.next() % opts.len() as u64) as usize].clone()
}

fn words(rng: &mut Rng, verb: &str) -> String {
    let mut out = verb.to_string();
    let n = rng.next() % 8;
    for _ in 0..n {
        let sep = if rng.chance(3) { "  " } else { " " };
        out.push_str(sep);
        if rng.chance(90) {
            out.push_str(rng.pick(KEYS));
            out.push('=');
            out.push_str(&value(rng));
        } else {
            out.push_str(rng.pick(&["flag", "x", "=", "k="]));
        }
    }
    if rng.chance(2) {
        out.push(' ');
    }
    out
}

fn reply_line(rng: &mut Rng) -> String {
    if rng.chance(25) {
        let mut l = format!("refused {}", rng.pick(CODES));
        if rng.chance(70) {
            l.push(' ');
            l.push_str(rng.pick(&["why", "two words", "", "a=b c", " lead"]));
        }
        if rng.chance(5) {
            l = "refused".into();
        }
        return l;
    }
    let verb = rng.pick(ANS_VERBS);
    words(rng, verb)
}

/// The keys each answer verb of version 3 takes.
fn keys_of(verb: &str) -> Option<&'static [&'static str]> {
    Some(match verb {
        "cuts" => &["attachment", "state", "count", "group", "opens", "rewound"],
        "done" => &["commit"],
        "snap" => &[
            "commit",
            "state",
            "number",
            "group",
            "manifest-len",
            "manifest-hash",
        ],
        "unreadable" => &["commit", "why"],
        "accepted" | "pending" | "expired" | "withdrawn" | "unknown" | "absent" | "retired"
        | "gone" => &[],
        _ => return None,
    })
}

/// The line with every pair whose key `verb` does not take left out.
fn known_only(line: &str) -> Option<String> {
    let mut it = line.split(' ');
    let verb = it.next()?;
    let keys = keys_of(verb)?;
    let mut out = verb.to_string();
    for w in it {
        match w.split_once('=') {
            Some((k, _)) if !keys.contains(&k) => continue,
            _ => {
                out.push(' ');
                out.push_str(w);
            }
        }
    }
    Some(out)
}

fn main() {
    let seeds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2_000_000);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut r3ok, mut r4only, mut q3ok, mut q4only, mut bad) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut examples: Vec<String> = Vec::new();
    let mut note = |what: String, bad: &mut u64| {
        *bad += 1;
        if examples.len() < 60 && !examples.contains(&what) {
            examples.push(what);
        }
    };
    for _ in 0..seeds {
        let line = reply_line(&mut rng);
        let a = std::panic::catch_unwind(|| v3::Reply::parse(&line));
        let b = std::panic::catch_unwind(|| v4::Reply::parse(&line));
        let (Ok(a), Ok(b)) = (a, b) else {
            note(format!("PANIC reply `{line}`"), &mut bad);
            continue;
        };
        match (&a, &b) {
            (Ok(a), Ok(b)) => {
                r3ok += 1;
                if format!("{a:?}") != format!("{b:?}") {
                    note(format!("DIFF reply `{line}`: {a:?} vs {b:?}"), &mut bad);
                }
            }
            (Ok(a), Err(e)) => note(format!("V4 REFUSES `{line}` ({e}); v3 {a:?}"), &mut bad),
            (Err(_), Ok(b)) => {
                r4only += 1;
                let verb = line.split(' ').next().unwrap_or("");
                let allowed = matches!(b, v4::Reply::Data(_) | v4::Reply::Volume(_))
                    || matches!(b, v4::Reply::Refused(v4::Code::Unrecognized | v4::Code::Range | v4::Code::Disk, _))
                    || known_only(&line).is_some_and(|k| {
                        v3::Reply::parse(&k).is_ok_and(|a| format!("{a:?}") == format!("{b:?}"))
                    });
                if !allowed {
                    note(format!("V4 ONLY `{line}` -> {b:?} (verb {verb})"), &mut bad);
                }
            }
            (Err(_), Err(_)) => {}
        }
        if let Ok(b) = &b {
            if !matches!(b, v4::Reply::Refused(v4::Code::Unrecognized, _)) {
                let again = v4::Reply::parse(&b.line());
                if again.as_ref() != Ok(b) {
                    note(format!("ROUND `{line}` -> `{}` -> {again:?}", b.line()), &mut bad);
                }
            }
        }

        let verb = rng.pick(REQ_VERBS);
        let line = words(&mut rng, verb);
        let a = std::panic::catch_unwind(|| v3::Request::parse(&line));
        let b = std::panic::catch_unwind(|| v4::Request::parse(&line));
        let (Ok(a), Ok(b)) = (a, b) else {
            note(format!("PANIC request `{line}`"), &mut bad);
            continue;
        };
        match (&a, &b) {
            (Ok(a), Ok(b)) => {
                q3ok += 1;
                if format!("{a:?}") != format!("{b:?}") {
                    note(format!("DIFF request `{line}`"), &mut bad);
                }
            }
            (Ok(_), Err(e)) => note(format!("V4 REFUSES request `{line}` ({e})"), &mut bad),
            (Err(_), Ok(b)) => {
                q4only += 1;
                if !matches!(b, v4::Request::Read(_) | v4::Request::Volume) {
                    note(format!("V4 ONLY request `{line}` -> {b:?}"), &mut bad);
                }
            }
            (Err(_), Err(_)) => {}
        }
        if let Ok(b) = &b {
            let again = v4::Request::parse(&b.line());
            if again.as_ref() != Ok(b) {
                note(format!("ROUND request `{line}` -> {again:?}"), &mut bad);
            }
        }
    }
    println!(
        "lines {seeds}: replies read by 3 {r3ok}, by 4 only {r4only}; requests read by 3 \
         {q3ok}, by 4 only {q4only}; findings {bad}"
    );
    for e in examples {
        println!("{e}");
    }
}
