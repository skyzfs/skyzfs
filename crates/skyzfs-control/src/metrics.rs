//! The Prometheus text endpoint that `skyzfsd serve` and `skyzfs-agent
//! run` share (M4.1 part B; `docs/skyzfs-m4-metrics-plan.md` §3): where it
//! listens, the text it answers (the text exposition format, version
//! 0.0.4), and a small HTTP/1.0 responder on `std::net` and
//! `std::os::unix::net`. What each program exposes is its own: the daemon
//! renders its status (`skyzfs_ublk::status::exposition`), the agent its
//! rounds (`skyzfs_agent::metrics`).
//!
//! # Where it listens
//!
//! Off unless asked. `--metrics-listen IP:PORT` takes an IP literal and a
//! port, and no name: nothing is looked up. The address must be a
//! loopback one (`127.0.0.0/8` or `::1`); any other, an IPv4 address
//! mapped into IPv6 among them, is refused ([`loopback`]), and the
//! program's command line is then a usage error. `--metrics-socket`
//! listens on a Unix stream socket of mode 0600: bare, at the program's
//! default place ([`SOCKET`] in a directory of its own); given as
//! `--metrics-socket=PATH`, at `PATH`. The two are not given together
//! ([`at`]). A path where something other than a socket is found is
//! refused, and so is a socket that answers (another endpoint's); a
//! socket there that does not, left by a process that was killed, is
//! replaced. The socket is made under another name beside it, given its
//! mode and then renamed into place, so that it is never found at `PATH`
//! with another mode.
//!
//! # What it answers
//!
//! `GET /metrics` alone, with `200` and the text ([`CONTENT_TYPE`]); a
//! query after the path is ignored. Any other path is `404`; the path
//! with any other method `405`. A request whose head is not whole within
//! [`REQUEST_MAX`] bytes is answered `431`; one that is not an HTTP
//! request line, `400`. Where the program has nothing to show yet (the
//! daemon before its first status), `503`. Each answer is HTTP/1.0 and
//! the connection is closed after it.
//!
//! # Limits
//!
//! One connection is answered at a time, on the responder's own thread.
//! Its request must be whole within [`READ_LIMIT`] from its accept, and
//! its answer written within [`WRITE_LIMIT`] from the first byte, however
//! the peer sends or takes its bytes: a scraper that stalls either way is
//! dropped, and the next connection is answered. The program's own work
//! never waits for the responder: the text is rendered from what the
//! program has already made (the daemon's last status), and nothing the
//! responder holds is held by anything else while a peer is read or
//! written.

use std::fmt::{self, Write as _};
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// The one path answered.
pub const PATH: &str = "/metrics";

/// The answer's content type: the text exposition format, version 0.0.4.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// How long a request has from its accept to be whole: 2 s.
pub const READ_LIMIT: Duration = Duration::from_secs(2);

/// How long an answer has from its first byte to be written whole: 2 s.
pub const WRITE_LIMIT: Duration = Duration::from_secs(2);

/// The most bytes a request's head may take, its blank line included.
pub const REQUEST_MAX: usize = 4096;

/// The socket's name in the program's own directory where
/// `--metrics-socket` is given bare.
pub const SOCKET: &str = "metrics";

/// How long [`Responder::close`] waits for the thread: one that is
/// answering a peer is left to end on its own limits.
const CLOSE_LIMIT: Duration = Duration::from_millis(500);

/// Where the endpoint listens, as the command line gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    /// `--metrics-listen IP:PORT`: a loopback address.
    Tcp(SocketAddr),
    /// `--metrics-socket[=PATH]`: a Unix socket at `PATH`, or at the
    /// program's default place where none is given.
    Unix(Option<PathBuf>),
}

/// Where the endpoint listens, with the default place filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    /// A loopback address.
    Tcp(SocketAddr),
    /// A Unix socket.
    Unix(PathBuf),
}

impl At {
    /// Where to listen, with `default` the socket's path where
    /// `--metrics-socket` was given bare.
    pub fn listen(&self, default: impl FnOnce() -> PathBuf) -> Listen {
        match self {
            At::Tcp(addr) => Listen::Tcp(*addr),
            At::Unix(Some(path)) => Listen::Unix(path.clone()),
            At::Unix(None) => Listen::Unix(default()),
        }
    }
}

/// `--metrics-listen`'s value: an IP literal and a port (`127.0.0.1:9100`,
/// `[::1]:9100`), of a loopback address. A name is not looked up, and any
/// other address is refused, with why.
pub fn loopback(text: &str) -> Result<SocketAddr, String> {
    let addr: SocketAddr = text.parse().map_err(|_| {
        format!(
            "--metrics-listen {text:?}: not IP:PORT with an IP literal (a name is not looked up; \
             an IPv6 address is given as [::1]:PORT)"
        )
    })?;
    if !addr.ip().is_loopback() {
        return Err(format!(
            "--metrics-listen {text:?}: {} is not a loopback address; the endpoint listens on \
             loopback only (127.0.0.0/8 or ::1)",
            addr.ip()
        ));
    }
    Ok(addr)
}

/// The endpoint the command line asks for: `listen`, the value of
/// `--metrics-listen` where given, and `socket`, `Some(None)` for a bare
/// `--metrics-socket` and `Some(Some(PATH))` for `--metrics-socket=PATH`.
/// Both given is refused: one endpoint per program.
pub fn at(listen: Option<&str>, socket: Option<Option<&str>>) -> Result<Option<At>, String> {
    match (listen, socket) {
        (Some(_), Some(_)) => {
            Err("--metrics-listen and --metrics-socket: one endpoint at most, not both".to_string())
        }
        (Some(text), None) => Ok(Some(At::Tcp(loopback(text)?))),
        (None, Some(Some(""))) => Err("--metrics-socket=: an empty path".to_string()),
        (None, Some(path)) => Ok(Some(At::Unix(path.map(PathBuf::from)))),
        (None, None) => Ok(None),
    }
}

/// The type of a family of samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    /// Only rises, from 0 at the program's start.
    Counter,
    /// Any value.
    Gauge,
}

impl Type {
    fn word(self) -> &'static str {
        match self {
            Type::Counter => "counter",
            Type::Gauge => "gauge",
        }
    }
}

/// A text in the exposition format, built family by family: each
/// family's `# TYPE` line once, before its samples, which are kept
/// together in the order they were added.
#[derive(Debug, Default)]
pub struct Exposition {
    families: Vec<(String, Type, Vec<String>)>,
}

/// Whether `name` may name a metric or a label: `[a-zA-Z_][a-zA-Z0-9_]*`
/// (a colon, which the format allows in a metric's name, is not used here).
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `value` as a label's value in the format: a backslash, a double quote
/// and a line feed escaped.
pub fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            c => escaped.push(c),
        }
    }
    escaped
}

impl Exposition {
    /// An empty text.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add the sample `name{labels} value` to its family, of type `kind`.
    /// A name or a label's name that the format does not take, or a
    /// family given another type before, adds nothing: the names are the
    /// programs' own, and the tests hold each one.
    pub fn sample(
        &mut self,
        name: &str,
        kind: Type,
        labels: &[(&str, &str)],
        value: impl fmt::Display,
    ) {
        if !valid_name(name) || !labels.iter().all(|(label, _)| valid_name(label)) {
            return;
        }
        let mut line = name.to_string();
        if !labels.is_empty() {
            line.push('{');
            for (i, (label, value)) in labels.iter().enumerate() {
                if i > 0 {
                    line.push(',');
                }
                let _ = write!(line, "{label}=\"{}\"", escape(value));
            }
            line.push('}');
        }
        let _ = write!(line, " {value}");
        match self.families.iter_mut().find(|(n, _, _)| n == name) {
            Some((_, k, samples)) if *k == kind => samples.push(line),
            Some(_) => {}
            None => self.families.push((name.to_string(), kind, vec![line])),
        }
    }

    /// The text: for each family its `# TYPE` line and its samples, each
    /// line ended by a line feed.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for (name, kind, samples) in &self.families {
            let _ = writeln!(text, "# TYPE {name} {}", kind.word());
            for sample in samples {
                text.push_str(sample);
                text.push('\n');
            }
        }
        text
    }
}

/// A sample as [`parse`] reads it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// The metric's name.
    pub name: String,
    /// Its family's type, from the `# TYPE` line before it.
    pub kind: Type,
    /// Its labels, in order, unescaped.
    pub labels: Vec<(String, String)>,
    /// Its value, as written.
    pub value: String,
}

impl Sample {
    /// The value of the label `name`.
    pub fn label(&self, name: &str) -> Option<&str> {
        self.labels
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Read a text of the format back, strictly, as the tests and a rig hold
/// it: each sample after its family's `# TYPE` line, each family's
/// samples together and its type line once, names the format takes, label
/// values quoted with the three escapes only, no sample twice, and each
/// value a number. Any other line is an error, with the line.
pub fn parse(text: &str) -> Result<Vec<Sample>, String> {
    let mut samples: Vec<Sample> = Vec::new();
    let mut typed: Vec<(String, Type)> = Vec::new();
    for line in text.lines() {
        let bad = |why: &str| format!("{why}: {line:?}");
        if let Some(rest) = line.strip_prefix("# TYPE ") {
            let (name, kind) = rest.split_once(' ').ok_or_else(|| bad("a type line"))?;
            let kind = match kind {
                "counter" => Type::Counter,
                "gauge" => Type::Gauge,
                _ => return Err(bad("a type")),
            };
            if !valid_name(name) || typed.iter().any(|(n, _)| n == name) {
                return Err(bad("a family named twice or badly"));
            }
            typed.push((name.to_string(), kind));
            continue;
        }
        if line.starts_with('#') || line.is_empty() {
            return Err(bad("a line this text never has"));
        }
        let (series, value) = line.rsplit_once(' ').ok_or_else(|| bad("a sample"))?;
        if value.parse::<f64>().is_err() {
            return Err(bad("a value"));
        }
        let (name, labels) = match series.split_once('{') {
            None => (series, Vec::new()),
            Some((name, rest)) => {
                let body = rest.strip_suffix('}').ok_or_else(|| bad("labels"))?;
                (name, parse_labels(body).map_err(|why| bad(&why))?)
            }
        };
        let Some((family, kind)) = typed.last() else {
            return Err(bad("a sample before any type line"));
        };
        if family != name {
            return Err(bad("a sample not under its own type line"));
        }
        if samples.iter().any(|s| s.name == name && s.labels == labels) {
            return Err(bad("a sample given twice"));
        }
        samples.push(Sample {
            name: name.to_string(),
            kind: *kind,
            labels,
            value: value.to_string(),
        });
    }
    Ok(samples)
}

/// `name="value",...`, the values unescaped.
fn parse_labels(body: &str) -> Result<Vec<(String, String)>, String> {
    let mut labels: Vec<(String, String)> = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let (name, after) = rest.split_once("=\"").ok_or("a label")?;
        if !valid_name(name) || labels.iter().any(|(n, _)| n == name) {
            return Err(format!("the label {name:?}"));
        }
        let mut value = String::new();
        let mut chars = after.char_indices();
        let end = loop {
            match chars.next() {
                None => return Err("a label value with no end".into()),
                Some((i, '"')) => break i,
                Some((_, '\\')) => match chars.next() {
                    Some((_, '\\')) => value.push('\\'),
                    Some((_, '"')) => value.push('"'),
                    Some((_, 'n')) => value.push('\n'),
                    _ => return Err("an escape".into()),
                },
                Some((_, c)) => value.push(c),
            }
        };
        labels.push((name.to_string(), value));
        rest = &after[end + 1..];
        rest = match rest.strip_prefix(',') {
            Some(more) if !more.is_empty() => more,
            Some(_) => return Err("a comma with no label after it".into()),
            None if rest.is_empty() => rest,
            None => return Err("labels not separated by a comma".into()),
        };
    }
    Ok(labels)
}

/// What the program answers `GET /metrics` with: the text, or `None`
/// where it has nothing to show yet (`503`). Called on the responder's
/// thread, once a request is whole.
pub type Render = Box<dyn FnMut() -> Option<String> + Send>;

/// A listener bound and not yet answered ([`Bound::answer`]): bound first,
/// so that a program can refuse to start where it cannot listen, before
/// it changes anything.
#[derive(Debug)]
pub struct Bound {
    listener: Listener,
    at: Listen,
}

#[derive(Debug)]
enum Listener {
    Tcp(TcpListener),
    Unix(UnixListener),
}

/// Bind `listen`. A Unix socket's path where something other than a
/// socket is, or a socket that answers, is refused; a socket there that
/// does not answer is replaced.
pub fn bind(listen: &Listen) -> io::Result<Bound> {
    match listen {
        Listen::Tcp(addr) => {
            let listener = TcpListener::bind(addr)?;
            let at = Listen::Tcp(listener.local_addr()?);
            Ok(Bound {
                listener: Listener::Tcp(listener),
                at,
            })
        }
        Listen::Unix(path) => Ok(Bound {
            listener: Listener::Unix(bind_unix(path)?),
            at: Listen::Unix(path.clone()),
        }),
    }
}

/// A Unix socket of mode 0600 at `path`, made beside it and renamed into
/// place.
fn bind_unix(path: &Path) -> io::Result<UnixListener> {
    let not_a_socket = |at: &Path| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "{} is there and is not a socket: it is left as it is",
                at.display()
            ),
        )
    };
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: names no file", path.display()),
        )
    })?;
    let mut beside = name.to_os_string();
    beside.push(".new");
    let beside = path.with_file_name(beside);
    for at in [path, beside.as_path()] {
        match fs::symlink_metadata(at) {
            Ok(meta) if !meta.file_type().is_socket() => return Err(not_a_socket(at)),
            Ok(_) | Err(_) => {}
        }
    }
    // A socket that answers is another endpoint's (a second daemon or
    // agent at the same place): it is left to it. One that does not is
    // left by a process that ended, and is replaced.
    if UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!(
                "{}: another endpoint answers there: it is left to it",
                path.display()
            ),
        ));
    }
    match fs::remove_file(&beside) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&beside)?;
    let made = fs::set_permissions(&beside, fs::Permissions::from_mode(0o600))
        .and_then(|()| fs::rename(&beside, path));
    if let Err(e) = made {
        let _ = fs::remove_file(&beside);
        return Err(e);
    }
    Ok(listener)
}

impl Bound {
    /// Where it listens: a port the system chose is filled in.
    pub fn at(&self) -> &Listen {
        &self.at
    }

    /// Answer the connections on a thread of its own, named `name`, with
    /// `render`'s text. Where the thread cannot start, the listener is
    /// closed and a Unix socket removed.
    pub fn answer(self, name: &str, render: Render) -> io::Result<Responder> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ended_tx, ended) = mpsc::channel();
        let Bound { listener, at } = self;
        let spawned = std::thread::Builder::new().name(name.into()).spawn({
            let stop = Arc::clone(&stop);
            move || {
                answer_all(&listener, render, &stop);
                let _ = ended_tx.send(());
            }
        });
        let thread = match spawned {
            Ok(thread) => thread,
            Err(e) => {
                if let Listen::Unix(path) = &at {
                    let _ = fs::remove_file(path);
                }
                return Err(e);
            }
        };
        Ok(Responder {
            at,
            stop,
            ended,
            thread: Some(thread),
        })
    }
}

/// The responder's thread, answering until [`Responder::close`] or its
/// drop. Its socket is removed then.
#[derive(Debug)]
pub struct Responder {
    at: Listen,
    stop: Arc<AtomicBool>,
    ended: mpsc::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Responder {
    /// Where it listens.
    pub fn at(&self) -> &Listen {
        &self.at
    }

    /// Stop answering, and remove a Unix socket. Whether the thread
    /// ended within a short limit: one in the middle of a connection is
    /// left to end within the read and write limits, and answers nothing
    /// after it.
    pub fn close(mut self) -> bool {
        self.stopped()
    }

    fn stopped(&mut self) -> bool {
        let Some(thread) = self.thread.take() else {
            return true;
        };
        self.stop.store(true, Ordering::SeqCst);
        // The thread waits in accept(): a connection of our own wakes it,
        // and it sees the flag before it reads anything.
        match &self.at {
            Listen::Tcp(addr) => {
                let _ = TcpStream::connect_timeout(addr, CLOSE_LIMIT);
            }
            Listen::Unix(path) => {
                let _ = UnixStream::connect(path);
            }
        }
        let ended = self.ended.recv_timeout(CLOSE_LIMIT).is_ok();
        if ended {
            let _ = thread.join();
        }
        if let Listen::Unix(path) = &self.at {
            let _ = fs::remove_file(path);
        }
        ended
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        let _ = self.stopped();
    }
}

/// A connection's stream, whichever the socket.
trait Peer: Read + Write {
    fn read_limit(&self, limit: Duration) -> io::Result<()>;
    fn write_limit(&self, limit: Duration) -> io::Result<()>;
}

impl Peer for TcpStream {
    fn read_limit(&self, limit: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(limit))
    }
    fn write_limit(&self, limit: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(limit))
    }
}

impl Peer for UnixStream {
    fn read_limit(&self, limit: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(limit))
    }
    fn write_limit(&self, limit: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(limit))
    }
}

fn answer_all(listener: &Listener, mut render: Render, stop: &AtomicBool) {
    loop {
        match listener {
            Listener::Tcp(listener) => {
                let accepted = listener.accept();
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Ok((mut stream, _)) = accepted {
                    answer_one(&mut stream, &mut render, READ_LIMIT, WRITE_LIMIT);
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                } else {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Listener::Unix(listener) => {
                let accepted = listener.accept();
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Ok((mut stream, _)) = accepted {
                    answer_one(&mut stream, &mut render, READ_LIMIT, WRITE_LIMIT);
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                } else {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}

/// Why a request was not read whole.
#[derive(Debug, PartialEq, Eq)]
enum Unread {
    /// Its head passed [`REQUEST_MAX`]: answered `431`.
    TooLarge,
    /// The peer closed, failed, or was not done within the limit:
    /// dropped with no answer.
    Gone,
}

/// Read a request's head within `limit` of now.
fn read_head(peer: &mut impl Peer, limit: Duration) -> Result<Vec<u8>, Unread> {
    let until = Instant::now() + limit;
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || peer.read_limit(left).is_err() {
            return Err(Unread::Gone);
        }
        let n = match peer.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(Unread::Gone),
            Ok(n) => n,
        };
        head.extend_from_slice(&chunk[..n]);
        let ends = |end: &[u8]| head.windows(end.len()).position(|w| w == end);
        if let Some(at) = ends(b"\r\n\r\n")
            .map(|at| at + 4)
            .or_else(|| ends(b"\n\n").map(|at| at + 2))
        {
            if at <= REQUEST_MAX {
                head.truncate(at);
                return Ok(head);
            }
            return Err(Unread::TooLarge);
        }
        if head.len() > REQUEST_MAX {
            return Err(Unread::TooLarge);
        }
    }
}

/// The status line and the body of the answer to `head`.
fn answer_to(head: &[u8], render: &mut Render) -> (&'static str, Option<String>) {
    let line = head
        .split(|b| *b == b'\n')
        .next()
        .and_then(|line| std::str::from_utf8(line).ok())
        .map(|line| line.trim_end_matches('\r'))
        .unwrap_or("");
    let mut words = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return ("400 Bad Request", None);
    };
    if method.is_empty() || !version.starts_with("HTTP/1.") {
        return ("400 Bad Request", None);
    }
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    if path != PATH {
        return ("404 Not Found", None);
    }
    if method != "GET" {
        return ("405 Method Not Allowed", None);
    }
    match render() {
        Some(text) => ("200 OK", Some(text)),
        None => ("503 Service Unavailable", None),
    }
}

/// Answer one connection: its request read within `read_limit`, its
/// answer written within `write_limit`.
fn answer_one(
    peer: &mut impl Peer,
    render: &mut Render,
    read_limit: Duration,
    write_limit: Duration,
) {
    let (status, body) = match read_head(peer, read_limit) {
        Ok(head) => answer_to(&head, render),
        Err(Unread::TooLarge) => ("431 Request Header Fields Too Large", None),
        Err(Unread::Gone) => return,
    };
    let body = body.unwrap_or_else(|| format!("{status}\n"));
    let allow = if status.starts_with("405") {
        "Allow: GET\r\n"
    } else {
        ""
    };
    let answer = format!(
        "HTTP/1.0 {status}\r\nContent-Type: {CONTENT_TYPE}\r\nContent-Length: {}\r\n{allow}\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = write_within(peer, answer.as_bytes(), write_limit);
}

/// Write `bytes` whole within `limit` of now.
fn write_within(peer: &mut impl Peer, mut bytes: &[u8], limit: Duration) -> io::Result<()> {
    let until = Instant::now() + limit;
    while !bytes.is_empty() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        peer.write_limit(left)?;
        match peer.write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    peer.flush()
}

#[cfg(test)]
mod tests;
