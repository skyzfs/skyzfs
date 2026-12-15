use super::*;
use skyzfs_control::metrics::{self, At, Listen, Sample, Type as Kind};
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn sample_of<'a>(samples: &'a [Sample], name: &str) -> &'a Sample {
    samples
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

/// The text names each figure as the module's table says, with its type,
/// its value and the volume, and nothing else. Mutant: a figure missing
/// or misnamed, the rounds a gauge, a flag's value not 0 or 1.
#[test]
fn the_text_has_each_figure_and_nothing_else() {
    let figures = Figures {
        rounds: 7,
        last_round_failed: true,
        last_round_took_ms: 1_234,
        under_way: 2,
        scrub_told: true,
    };
    let text = exposition(&figures, "/srv/v\"1\"");
    let samples = metrics::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let want = [
        ("skyzfs_agent_rounds_total", Kind::Counter, "7"),
        ("skyzfs_agent_last_round_failed", Kind::Gauge, "1"),
        ("skyzfs_agent_last_round_took_ms", Kind::Gauge, "1234"),
        ("skyzfs_agent_publishes_under_way", Kind::Gauge, "2"),
        ("skyzfs_agent_scrub_told", Kind::Gauge, "1"),
    ];
    assert_eq!(samples.len(), want.len(), "{text}");
    for (name, kind, value) in want {
        let s = sample_of(&samples, name);
        assert_eq!((s.kind, s.value.as_str()), (kind, value), "{name}");
        assert_eq!(
            s.labels,
            vec![("volume".to_string(), "/srv/v\"1\"".to_string())]
        );
    }
    let zero = exposition(&Figures::default(), "/v");
    let samples = metrics::parse(&zero).expect("read");
    assert!(samples.iter().all(|s| s.value == "0"), "{zero}");
}

/// The endpoint as `run` wires it: the figures the rounds' thread hands
/// over, read by the responder's thread at each scrape, over the bare
/// socket in the agent's directory.
#[test]
fn the_endpoint_answers_the_figures_handed_over_last() {
    let dir = tempfile::tempdir().expect("a directory");
    let listen = At::Unix(None).listen(|| dir.path().join(metrics::SOCKET));
    let Listen::Unix(path) = &listen else {
        panic!("a socket");
    };
    let path = path.clone();
    let shared = Arc::new(Mutex::new(Figures::default()));
    let responder = metrics::bind(&listen)
        .expect("bound")
        .answer(
            "agent-metrics-test",
            Box::new({
                let shared = Arc::clone(&shared);
                move || {
                    let figures = *shared.lock().unwrap_or_else(|p| p.into_inner());
                    Some(exposition(&figures, "/v"))
                }
            }),
        )
        .expect("answering");
    let scrape = || {
        let mut stream = UnixStream::connect(&path).expect("connected");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("limit");
        stream
            .write_all(b"GET /metrics HTTP/1.0\r\n\r\n")
            .expect("asked");
        let mut text = String::new();
        stream.read_to_string(&mut text).expect("answered");
        let (_, body) = text.split_once("\r\n\r\n").expect("a head");
        metrics::parse(body).expect("read")
    };
    assert_eq!(sample_of(&scrape(), "skyzfs_agent_rounds_total").value, "0");
    *shared.lock().expect("lock") = Figures {
        rounds: 3,
        under_way: 1,
        ..Figures::default()
    };
    let samples = scrape();
    assert_eq!(sample_of(&samples, "skyzfs_agent_rounds_total").value, "3");
    assert_eq!(
        sample_of(&samples, "skyzfs_agent_publishes_under_way").value,
        "1"
    );
    assert!(responder.close());
}
