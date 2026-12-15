use super::*;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use skyzfs_control::metrics::{parse, Sample};
use skyzfs_ublk::pump::Counters;
use skyzfs_ublk::status::{Pace, StoreShown};

const GET: &[u8] = b"GET /metrics HTTP/1.0\r\n\r\n";

/// Scrape the socket at `path`: the status line and the samples.
fn scrape(path: &Path) -> (String, Vec<Sample>) {
    let mut stream = UnixStream::connect(path).expect("connected");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("a limit");
    stream.write_all(GET).expect("asked");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).expect("the answer");
    let text = String::from_utf8(bytes).expect("UTF-8");
    let (head, body) = text.split_once("\r\n\r\n").expect("a head");
    let status = head.lines().next().unwrap_or("").to_string();
    let samples = if status.ends_with("200 OK") {
        parse(body).unwrap_or_else(|e| panic!("{e}\n{body}"))
    } else {
        Vec::new()
    };
    (status, samples)
}

fn value_of(samples: &[Sample], name: &str) -> Option<String> {
    samples
        .iter()
        .find(|s| s.name == name)
        .map(|s| s.value.clone())
}

/// The status as `serve`'s status thread makes it.
fn made(counters: &Counters, shown: &StoreShown, failures: u64) -> Status {
    Status {
        version: status::VERSION,
        pid: std::process::id(),
        queues: 1,
        depth: 64,
        boot: [7; 16],
        identity: [3; 16],
        written_ms: 1,
        counters: *counters,
        failures,
        first_write_copies: 0,
        start_ms: 5,
        shown: *shown,
    }
}

/// The endpoint as `serve` wires it: bound bare in the volume's run
/// directory (mode 0600), answering from the status thread's last status
/// while that thread writes the file. Two scrapers that stall (one that
/// sends nothing, one that sends half a request) are dropped at the read
/// limit, and meanwhile the queue's thread posts without waiting for
/// them: no post takes long. Once they are gone, a scrape shows the last
/// counters posted, as the status file does. Mutant: the status kept for
/// the endpoint only at the first write (plant M1: the endpoint then
/// shows the start's counters for good), or the endpoint's text read
/// under the board's lock.
#[test]
fn a_stalled_scraper_holds_up_no_post_and_the_text_follows_the_status() {
    let dir = tempfile::tempdir().expect("a directory");
    let run_dir = dir.path().join("v-1-2");
    std::fs::create_dir(&run_dir).expect("the volume's run directory");
    let path = run_dir.join(status::STATUS);
    let board = Arc::new(Board::new());
    let publisher = std::thread::spawn({
        let board = Arc::clone(&board);
        move || {
            board.publish_with_store(Pace::new(20), |counters, shown, failures| {
                publish(&board, &path, made(counters, shown, failures))
            })
        }
    });
    let bound = bind(&At::Unix(None), &run_dir).expect("bound");
    let socket = run_dir.join(metrics::SOCKET);
    let mode = std::fs::metadata(&socket)
        .expect("there")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    let responder =
        answer(bound, Arc::clone(&board), "/v/a".into(), Some([0xab; 16])).expect("answering");
    // Two scrapers that stall.
    let _silent = UnixStream::connect(&socket).expect("connected");
    let mut half = UnixStream::connect(&socket).expect("connected");
    half.write_all(b"GET /metr").expect("half a request");
    // The queue's thread posts, one post a millisecond, for 3 s.
    let began = Instant::now();
    let mut longest = Duration::ZERO;
    let mut reads = 0;
    while began.elapsed() < Duration::from_secs(3) {
        reads += 1;
        let post = Instant::now();
        board.post(Counters {
            reads,
            ..Counters::default()
        });
        longest = longest.max(post.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        longest < Duration::from_millis(100),
        "a post took {longest:?}"
    );
    // The text shows the last counters posted, within the status's
    // interval and the time the stalled ones are held.
    let until = Instant::now() + Duration::from_secs(10);
    let shown = loop {
        let (status, samples) = scrape(&socket);
        assert_eq!(status, "HTTP/1.0 200 OK");
        let shown = value_of(&samples, "skyzfs_reads_total");
        if shown.as_deref() == Some(&reads.to_string()) || Instant::now() > until {
            break (shown, samples);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(shown.0, Some(reads.to_string()));
    let samples = shown.1;
    assert_eq!(
        samples
            .iter()
            .find(|s| s.name == "skyzfs_start_info")
            .and_then(|s| s.label("start")),
        Some("ab".repeat(16).as_str())
    );
    assert!(samples.iter().all(|s| s.label("volume") == Some("/v/a")));
    // The file says the same.
    let file = status::read(&run_dir.join(status::STATUS))
        .expect("read")
        .expect("a status");
    assert_eq!(file.counters.reads, reads);
    board.stop();
    assert_eq!(publisher.join().expect("the publisher"), 0);
    assert!(responder.close());
    assert!(!socket.exists(), "removed at the close");
}

/// Before the first status the endpoint answers 503, and a socket's place
/// that holds something else refuses the start with why.
#[test]
fn before_the_first_status_503_and_a_place_taken_refuses() {
    let dir = tempfile::tempdir().expect("a directory");
    let board = Arc::new(Board::new());
    let socket = dir.path().join("m.sock");
    let bound = bind(&At::Unix(Some(socket.clone())), dir.path()).expect("bound");
    let _responder = answer(bound, board, "/v/a".into(), None).expect("answering");
    assert_eq!(scrape(&socket).0, "HTTP/1.0 503 Service Unavailable");

    let taken = dir.path().join("taken");
    std::fs::create_dir(&taken).expect("a directory there");
    let why = bind(&At::Unix(Some(taken)), dir.path()).expect_err("refused");
    assert!(why.contains("not a socket"), "{why}");
}

/// The label is the volume's directory, made canonical: two paths to one
/// directory give one label.
#[test]
fn the_volume_label_is_the_canonical_directory() {
    let dir = tempfile::tempdir().expect("a directory");
    let volume = dir.path().join("vol");
    std::fs::create_dir(&volume).expect("made");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&volume, &link).expect("a link");
    assert_eq!(volume_label(&link), volume_label(&volume));
    assert_eq!(
        volume_label(&volume),
        std::fs::canonicalize(&volume)
            .expect("canonical")
            .display()
            .to_string()
    );
    assert_eq!(volume_label(Path::new("/no/such")), "/no/such");
}
