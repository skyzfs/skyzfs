// Review probe for #195 (not for commit). It was inserted in
// bins/skyzfsd/src/control/tests.rs, mod socket, before
// close_ends_the_thread_at_once, and run with
//   cargo test -p skyzfsd --lib review_probe -- --nocapture
// Output on a523c82:
//   REVIEW PROBE slow reader: 1048610 bytes read in all; the other client's
//   request waited 21.001410915s (IO_LIMIT 10s) and got Ok(Pending)

/// REVIEW PROBE (not for commit): a client that reads a `data` answer
/// slowly holds the channel's one thread past IO_LIMIT, and another
/// client's request waits behind it.
#[test]
fn review_probe_a_slow_reader_holds_the_channel() {
    use std::time::Instant;
    let dir = dir();
    let path = dir.path().join(SOCKET);
    let handler: Handler = Box::new(|request: &Request, _| match request {
        Request::Read(r) => Reply::Data(vec![0x5a; r.len]),
        _ => Reply::Pending,
    });
    let channel = Channel::open(&path, handler).expect("open");
    let mut slow = UnixStream::connect(&path).expect("connect");
    slow.write_all(format!("{HELLO}\nread off=0 len={READ_MAX}\n").as_bytes())
        .expect("written");
    std::thread::sleep(Duration::from_millis(300));
    let other = std::thread::spawn({
        let path = path.clone();
        move || {
            let began = Instant::now();
            let reply = ask(&path, &Request::Progress("t".into()), &[], Duration::from_secs(90));
            (began.elapsed(), reply.map_err(|e| e.to_string()))
        }
    });
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0;
    for _ in 0..3 {
        std::thread::sleep(Duration::from_secs(7));
        got += slow.read(&mut buf).expect("read");
    }
    let mut rest = Vec::new();
    slow.read_to_end(&mut rest).expect("the rest");
    got += rest.len();
    let (waited, reply) = other.join().expect("the other client");
    println!(
        "REVIEW PROBE slow reader: {got} bytes read in all; the other client's request \
         waited {waited:?} (IO_LIMIT {IO_LIMIT:?}) and got {reply:?}"
    );
    assert!(channel.close());
}
