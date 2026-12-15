use super::*;
use std::net::Shutdown;

/// An answer as a scraper reads it: the status line, the headers and
/// the body.
#[derive(Debug)]
struct Answer {
    status: String,
    headers: Vec<String>,
    body: String,
}

fn parse_answer(bytes: &[u8]) -> Answer {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("a head and a body: {text:?}"));
    let mut lines = head.split("\r\n");
    let status = lines.next().expect("a status line").to_string();
    Answer {
        status,
        headers: lines.map(str::to_string).collect(),
        body: body.to_string(),
    }
}

/// Send `request` on `stream` and read the answer to its end, within
/// `limit`.
fn exchange<S: Read + Write>(stream: &mut S, request: &[u8]) -> Answer {
    stream.write_all(request).expect("the request written");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).expect("the answer read");
    parse_answer(&bytes)
}

fn tcp_scrape(addr: SocketAddr, request: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(addr).expect("connected");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read limit");
    exchange(&mut stream, request)
}

fn unix_scrape(path: &Path, request: &[u8]) -> Answer {
    let mut stream = UnixStream::connect(path).expect("connected");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read limit");
    exchange(&mut stream, request)
}

const GET: &[u8] = b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nAccept: */*\r\n\r\n";

fn text(text: &'static str) -> Render {
    Box::new(move || Some(text.to_string()))
}

fn on_loopback(render: Render) -> (Responder, SocketAddr) {
    let addr = loopback("127.0.0.1:0").expect("loopback");
    let bound = bind(&Listen::Tcp(addr)).expect("bound");
    let Listen::Tcp(addr) = *bound.at() else {
        panic!("a TCP endpoint");
    };
    (
        bound.answer("metrics-test", render).expect("answering"),
        addr,
    )
}

/// `--metrics-listen` takes an IP literal of a loopback address and a
/// port, and nothing else. Mutant: a non-loopback address accepted (the
/// loopback check left out), or a name looked up.
#[test]
fn only_a_loopback_ip_literal_is_taken() {
    for good in [
        "127.0.0.1:9100",
        "127.1.2.3:80",
        "[::1]:9100",
        "127.0.0.1:0",
    ] {
        let addr = loopback(good).unwrap_or_else(|e| panic!("{good}: {e}"));
        assert!(addr.ip().is_loopback(), "{good}");
    }
    for bad in [
        "0.0.0.0:9100",
        "10.0.0.1:9100",
        "192.168.1.2:80",
        "[::]:9100",
        "[::ffff:127.0.0.1]:9100",
        "[fe80::1]:9100",
        "localhost:9100",
        "127.0.0.1",
        "127.0.0.1:",
        "127.0.0.1:99999",
        "",
    ] {
        assert!(loopback(bad).is_err(), "{bad} taken");
    }
    let why = loopback("0.0.0.0:9100").expect_err("refused");
    assert!(why.contains("loopback"), "{why}");
}

/// One endpoint at most, and the bare socket asks for the default place.
#[test]
fn the_two_options_are_not_given_together() {
    assert_eq!(at(None, None), Ok(None));
    assert_eq!(
        at(Some("127.0.0.1:9100"), None),
        Ok(Some(At::Tcp("127.0.0.1:9100".parse().expect("addr"))))
    );
    assert_eq!(at(None, Some(None)), Ok(Some(At::Unix(None))));
    assert_eq!(
        at(None, Some(Some("/run/x/metrics"))),
        Ok(Some(At::Unix(Some(PathBuf::from("/run/x/metrics")))))
    );
    assert!(at(Some("127.0.0.1:9100"), Some(None)).is_err());
    assert!(at(None, Some(Some(""))).is_err());
    assert!(at(Some("10.1.1.1:9100"), None).is_err());
    let default = || PathBuf::from("/run/v/metrics");
    assert_eq!(
        At::Unix(None).listen(default),
        Listen::Unix(PathBuf::from("/run/v/metrics"))
    );
}

/// A family's `# TYPE` line comes once, before its samples, which stay
/// together whatever order they were added in; a label's value is
/// escaped. Mutant: no escape, a type line per sample.
#[test]
fn the_text_groups_each_family_and_escapes_label_values() {
    let mut e = Exposition::new();
    e.sample("a_total", Type::Counter, &[("volume", "v\"1\\\n")], 3);
    e.sample("b", Type::Gauge, &[], -2);
    e.sample("a_total", Type::Counter, &[("volume", "w")], 4);
    // Not the format's names, or another type for a family: nothing.
    e.sample("a-b", Type::Gauge, &[], 1);
    e.sample("c", Type::Gauge, &[("bad-label", "x")], 1);
    e.sample("b", Type::Counter, &[], 5);
    assert_eq!(
        e.text(),
        "# TYPE a_total counter\n\
         a_total{volume=\"v\\\"1\\\\\\n\"} 3\n\
         a_total{volume=\"w\"} 4\n\
         # TYPE b gauge\n\
         b -2\n"
    );
    assert!(valid_name("skyzfs_put_bytes_total"));
    assert!(!valid_name("9a") && !valid_name("") && !valid_name("a:b"));
}

/// `GET /metrics` is answered with the text and its type; any other
/// path is 404, any other method 405, a line that is not HTTP 400, and
/// nothing to show yet 503. Mutant: another path answered, a POST
/// answered, the type left out.
#[test]
fn only_get_of_the_metrics_path_is_answered() {
    let (responder, addr) = on_loopback(text("m 1\n"));
    let answer = tcp_scrape(addr, GET);
    assert_eq!(answer.status, "HTTP/1.0 200 OK", "{answer:?}");
    assert!(
        answer
            .headers
            .iter()
            .any(|h| h == &format!("Content-Type: {CONTENT_TYPE}")),
        "{answer:?}"
    );
    assert_eq!(answer.body, "m 1\n");
    // A query is ignored; HTTP/1.0 is taken, and a head ended by bare
    // line feeds.
    let answer = tcp_scrape(addr, b"GET /metrics?x=1 HTTP/1.0\n\n");
    assert_eq!(answer.status, "HTTP/1.0 200 OK", "{answer:?}");
    for (request, status) in [
        (&b"GET / HTTP/1.1\r\n\r\n"[..], "HTTP/1.0 404 Not Found"),
        (b"GET /metricsx HTTP/1.1\r\n\r\n", "HTTP/1.0 404 Not Found"),
        (b"GET /other HTTP/1.1\r\n\r\n", "HTTP/1.0 404 Not Found"),
        (
            b"POST /metrics HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.0 405 Method Not Allowed",
        ),
        (
            b"HEAD /metrics HTTP/1.1\r\n\r\n",
            "HTTP/1.0 405 Method Not Allowed",
        ),
        (
            b"PUT /metrics HTTP/1.1\r\n\r\n",
            "HTTP/1.0 405 Method Not Allowed",
        ),
        (b"GET /metrics\r\n\r\n", "HTTP/1.0 400 Bad Request"),
        (b"GET /metrics SPDY/3\r\n\r\n", "HTTP/1.0 400 Bad Request"),
    ] {
        let answer = tcp_scrape(addr, request);
        assert_eq!(
            answer.status,
            status,
            "{:?}: {answer:?}",
            String::from_utf8_lossy(request)
        );
        assert!(!answer.body.contains("m 1"), "{answer:?}");
    }
    let answer = tcp_scrape(addr, b"DELETE /metrics HTTP/1.1\r\n\r\n");
    assert!(
        answer.headers.iter().any(|h| h == "Allow: GET"),
        "{answer:?}"
    );
    assert!(responder.close());

    let (responder, addr) = on_loopback(Box::new(|| None));
    let answer = tcp_scrape(addr, GET);
    assert_eq!(answer.status, "HTTP/1.0 503 Service Unavailable");
    drop(responder);
}

/// A request whose head passes 4 KiB is refused (431) and the text is
/// not rendered for it; one just under is answered. Mutant: no bound
/// (the head read on).
#[test]
fn a_request_over_four_kib_is_refused() {
    let rendered = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (_responder, addr) = on_loopback(Box::new({
        let rendered = Arc::clone(&rendered);
        move || {
            rendered.fetch_add(1, Ordering::SeqCst);
            Some("m 1\n".to_string())
        }
    }));
    let pad = |len: usize| {
        let mut request = b"GET /metrics HTTP/1.1\r\nX-Pad: ".to_vec();
        let end = b"\r\n\r\n";
        request.resize(len - end.len(), b'a');
        request.extend_from_slice(end);
        request
    };
    let answer = tcp_scrape(addr, &pad(REQUEST_MAX));
    assert_eq!(answer.status, "HTTP/1.0 200 OK", "{answer:?}");
    // Over the bound by a byte, whole; and one byte over with no end in
    // sight and the connection kept open: refused at once, not at the
    // read limit. Every byte is read before the answer, so it arrives.
    let mut endless = b"GET /metrics HTTP/1.1\r\nX-Pad: ".to_vec();
    endless.resize(REQUEST_MAX + 1, b'a');
    for request in [pad(REQUEST_MAX + 1), endless] {
        let began = Instant::now();
        let answer = tcp_scrape(addr, &request);
        assert_eq!(
            answer.status, "HTTP/1.0 431 Request Header Fields Too Large",
            "{answer:?}"
        );
        assert!(began.elapsed() < READ_LIMIT / 2, "{:?}", began.elapsed());
    }
    // Far over: the responder may close before every byte is taken, and
    // the answer may then be lost; it is never the text.
    let mut stream = TcpStream::connect(addr).expect("connected");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("limit");
    // A write that fails is the refusal too.
    let _ = stream.write_all(&pad(64 * 1024));
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.starts_with("HTTP/1.0 431 ") || bytes.is_empty(),
        "{text}"
    );
    assert!(!text.contains("m 1"), "{text}");
    assert_eq!(rendered.load(Ordering::SeqCst), 1);
}

/// A scraper that sends its request a byte at a time, slowly, is dropped
/// within the read limit from its accept (not from its last byte), and
/// the scraper behind it is answered. Mutant: the limit per read and not
/// for the whole request (the slow scraper then holds the responder for
/// as long as it likes), or no read limit.
#[test]
fn a_slow_sender_is_dropped_within_the_read_limit() {
    let (_responder, addr) = on_loopback(text("m 1\n"));
    let slow = TcpStream::connect(addr).expect("connected");
    let began = Instant::now();
    let dripping = std::thread::spawn({
        let mut slow = slow.try_clone().expect("a clone");
        move || {
            for byte in GET.iter().cycle().take(200) {
                if slow.write_all(&[*byte]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
    std::thread::sleep(Duration::from_millis(100));
    let behind = tcp_scrape(addr, GET);
    let waited = began.elapsed();
    assert_eq!(behind.status, "HTTP/1.0 200 OK", "{behind:?}");
    assert!(
        waited >= READ_LIMIT - Duration::from_millis(200) && waited < READ_LIMIT * 2,
        "answered after {waited:?}"
    );
    // The slow one was closed, with no answer.
    let mut slow = slow;
    slow.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("limit");
    let mut bytes = Vec::new();
    let _ = slow.read_to_end(&mut bytes);
    assert!(bytes.is_empty(), "{}", String::from_utf8_lossy(&bytes));
    let _ = slow.shutdown(Shutdown::Both);
    let _ = dripping.join();
}

/// A scraper that sends nothing at all is dropped within the read limit.
#[test]
fn a_silent_peer_is_dropped_within_the_read_limit() {
    let (_responder, addr) = on_loopback(text("m 1\n"));
    let _silent = TcpStream::connect(addr).expect("connected");
    let began = Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let behind = tcp_scrape(addr, GET);
    assert_eq!(behind.status, "HTTP/1.0 200 OK", "{behind:?}");
    assert!(began.elapsed() < READ_LIMIT * 2, "{:?}", began.elapsed());
}

/// A scraper that asks and then never reads a large answer is dropped
/// within the write limit, and the scraper behind it is answered. Mutant:
/// no write limit (the responder waits on the stalled one for good), or
/// a limit per write.
#[test]
fn a_stalled_reader_is_dropped_within_the_write_limit() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(SOCKET);
    let big = "x".repeat(32 << 20);
    let bound = bind(&Listen::Unix(path.clone())).expect("bound");
    let _responder = bound
        .answer("metrics-test", Box::new(move || Some(big.clone())))
        .expect("answering");
    let mut stalled = UnixStream::connect(&path).expect("connected");
    stalled.write_all(GET).expect("asked");
    // Read a little, so that the answer is under way, then stall.
    let mut first = [0u8; 16];
    stalled.read_exact(&mut first).expect("the answer begun");
    let began = Instant::now();
    let behind = unix_scrape(&path, GET);
    let waited = began.elapsed();
    assert_eq!(behind.status, "HTTP/1.0 200 OK");
    assert_eq!(behind.body.len(), 32 << 20);
    assert!(waited < WRITE_LIMIT * 4, "answered after {waited:?}");
    drop(stalled);
}

/// The socket is made with mode 0600, a socket left at its path is
/// replaced, one that answers and anything that is not a socket are left
/// as they are and refused, and the socket is removed at the close.
/// Mutant: the umask's mode, a file removed to make room, a live socket
/// replaced.
#[test]
fn the_socket_has_mode_0600_and_replaces_only_a_socket_that_does_not_answer() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(SOCKET);
    // A socket left behind by a process that was killed.
    drop(UnixListener::bind(&path).expect("a stale socket"));
    let responder = bind(&Listen::Unix(path.clone()))
        .expect("bound")
        .answer("metrics-test", text("m 1\n"))
        .expect("answering");
    let mode = fs::symlink_metadata(&path)
        .expect("there")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    assert!(!path.with_file_name("metrics.new").exists());
    assert_eq!(unix_scrape(&path, GET).body, "m 1\n");
    // A second endpoint at the same place while the first answers.
    let taken = bind(&Listen::Unix(path.clone())).expect_err("refused");
    assert_eq!(taken.kind(), io::ErrorKind::AddrInUse, "{taken}");
    assert_eq!(unix_scrape(&path, GET).body, "m 1\n");
    assert!(responder.close());
    assert!(!path.exists(), "removed at the close");

    let file = dir.path().join("a-file");
    fs::write(&file, b"keep me").expect("a file");
    let refused = bind(&Listen::Unix(file.clone())).expect_err("refused");
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists, "{refused}");
    assert_eq!(fs::read(&file).expect("kept"), b"keep me");
}

/// The reader takes what [`Exposition`] writes, and refuses what the
/// format does not: a sample before its type line, a family split, a
/// sample twice, a bad escape, a value that is not a number.
#[test]
fn the_reader_takes_the_text_and_refuses_what_the_format_does_not() {
    let mut e = Exposition::new();
    e.sample("a_total", Type::Counter, &[("volume", "v\"\\\n,x")], 3);
    e.sample("b", Type::Gauge, &[("volume", "v"), ("kind", "node")], -2);
    let samples = parse(&e.text()).expect("read");
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].label("volume"), Some("v\"\\\n,x"));
    assert_eq!(samples[0].kind, Type::Counter);
    assert_eq!(samples[1].label("kind"), Some("node"));
    assert_eq!(samples[1].value, "-2");
    for bad in [
        "a 1\n",
        "# TYPE a gauge\na x\n",
        "# TYPE a gauge\nb 1\n",
        "# TYPE a gauge\na 1\na 2\n",
        "# TYPE a gauge\na 1\n# TYPE b gauge\nb 1\n# TYPE a gauge\na 2\n",
        "# TYPE a gauge\na{v=\"\\x\"} 1\n",
        "# TYPE a gauge\na{v=\"1\",} 1\n",
        "# TYPE a gauge\na{v=\"1\"w=\"2\"} 1\n",
        "# TYPE a summary\na 1\n",
        "# HELP a b\n",
        "\n",
    ] {
        assert!(parse(bad).is_err(), "{bad:?} taken");
    }
}
