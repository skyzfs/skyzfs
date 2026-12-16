//! `S3Store`: aws-sdk-s3 implementation (design §11).
//!
//! Works against MinIO with `force_path_style` and a custom endpoint.
//! Retries are delegated to the SDK's standard retry mode; the engine maps
//! exhausted retries to `NBD_EIO` (design §8.3, M2).
//!
//! **The SDK's resends** (M4.1). One `put` can send its body up to three
//! times below this boundary (the standard retry mode's default, which
//! is not changed here). [`S3Store::counting_resends`] puts an
//! interceptor in the client that sees each attempt of a `PutObject`
//! (`put` and `put_if` alike) before it is sent, and adds the body of
//! every attempt after the first to the meter, in the bucket of the view
//! the store is given: a store per view, so that the tag is fixed and no
//! operation has to carry it.
//!
//! Integration tests are env-gated: set `SKYNBD_S3_TEST_ENDPOINT` (e.g.
//! `http://127.0.0.1:9000`) plus standard AWS credential env vars, and the
//! conformance suite runs against the live endpoint (CI wires MinIO).

use std::ops::Range;
use std::sync::Arc;

use aws_sdk_s3::config::interceptors::BeforeTransmitInterceptorContextRef;
use aws_sdk_s3::config::{
    BehaviorVersion, ConfigBag, Credentials, Intercept, Region, RuntimeComponents,
};
use aws_sdk_s3::error::{BoxError, SdkError};
use aws_sdk_s3::Client;
use aws_smithy_runtime_api::client::orchestrator::Metadata;
use aws_smithy_runtime_api::client::retries::RequestAttempts;
use bytes::Bytes;

use crate::meter::{Meter, SdkCounting, View};
use crate::{ObjectStore, Precondition, Result, StoreError};

#[derive(Clone)]
pub struct S3Store {
    client: Client,
    bucket: String,
}

impl S3Store {
    /// Build from explicit parts (tests, MinIO) — no ambient config.
    pub async fn new(
        endpoint: &str,
        bucket: &str,
        access_key: &str,
        secret_key: &str,
        region: &str,
        force_path_style: bool,
    ) -> Self {
        let creds = Credentials::new(access_key, secret_key, None, None, "skynbd-static");
        let config = aws_sdk_s3::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .endpoint_url(endpoint)
            .region(Region::new(region.to_string()))
            .credentials_provider(creds)
            .force_path_style(force_path_style)
            .build();
        Self {
            client: Client::from_conf(config),
            bucket: bucket.to_string(),
        }
    }

    /// Build from ambient AWS config (auth design §5): the default
    /// credential chain resolves web identity
    /// (`AWS_WEB_IDENTITY_TOKEN_FILE` + `AWS_ROLE_ARN`, honoring
    /// `AWS_ENDPOINT_URL_STS`), env keys, profiles, and ECS/IMDS roles,
    /// refreshing session credentials before expiry. `None` endpoint or
    /// region defers to the environment too (`AWS_ENDPOINT_URL_S3`,
    /// `AWS_REGION`, profile).
    pub async fn from_env(
        endpoint: Option<&str>,
        bucket: &str,
        region: Option<&str>,
        force_path_style: bool,
    ) -> Self {
        let mut loader = aws_config::defaults(BehaviorVersion::latest());
        if let Some(r) = region {
            loader = loader.region(Region::new(r.to_string()));
        }
        if let Some(e) = endpoint {
            loader = loader.endpoint_url(e);
        }
        let shared = loader.load().await;
        let config = aws_sdk_s3::config::Builder::from(&shared)
            .force_path_style(force_path_style)
            .build();
        Self {
            client: Client::from_conf(config),
            bucket: bucket.to_string(),
        }
    }

    /// A store of this one's bucket and client configuration, its client
    /// counting the SDK's resends of a PUT's body on `meter` as `view`'s
    /// (this module's docs): in `put_bytes_sdk_extra_cut` for [`View::Cut`], in
    /// `put_bytes_sdk_extra_not_a_cut` for the others. The meter says
    /// from now on that the resends are counted and told apart
    /// ([`SdkCounting::Tagged`]). The retry behaviour is the client's as
    /// it was.
    pub fn counting_resends(&self, meter: Arc<Meter>, view: View) -> Self {
        let resends = Resends {
            meter: Arc::clone(&meter),
            cut: view.is_cut(),
        };
        let config = self
            .client
            .config()
            .to_builder()
            .interceptor(resends)
            .build();
        meter.sdk_counting(SdkCounting::Tagged);
        Self {
            client: Client::from_conf(config),
            bucket: self.bucket.clone(),
        }
    }

    /// Create the bucket if it doesn't exist (dev/test convenience).
    pub async fn ensure_bucket(&self) -> Result<()> {
        match self
            .client
            .create_bucket()
            .bucket(&self.bucket)
            .send()
            .await
        {
            Ok(_) => Ok(()),
            Err(SdkError::ServiceError(e))
                if e.err().is_bucket_already_owned_by_you()
                    || e.err().is_bucket_already_exists() =>
            {
                Ok(())
            }
            Err(e) => Err(StoreError::Backend(format!("create_bucket: {e}"))),
        }
    }
}

/// The interceptor of [`S3Store::counting_resends`]: before each attempt
/// of a `PutObject` is sent, the body of an attempt after the first is
/// added to the meter, as a cut's or not.
#[derive(Debug)]
struct Resends {
    meter: Arc<Meter>,
    cut: bool,
}

impl Intercept for Resends {
    fn name(&self) -> &'static str {
        "skynbd-store: the SDK's resends of a PUT"
    }

    fn read_before_transmit(
        &self,
        context: &BeforeTransmitInterceptorContextRef<'_>,
        _runtime_components: &RuntimeComponents,
        cfg: &mut ConfigBag,
    ) -> std::result::Result<(), BoxError> {
        let put = cfg
            .load::<Metadata>()
            .is_some_and(|operation| operation.name() == "PutObject");
        // The orchestrator counts attempts from 1.
        let attempt = cfg.load::<RequestAttempts>().map_or(1, |a| a.attempts());
        if put && attempt > 1 {
            let body = context.request().body();
            let bytes = body
                .content_length()
                .or_else(|| body.bytes().map(|b| b.len() as u64))
                .unwrap_or(0);
            self.meter.sdk_resent(self.cut, bytes);
        }
        Ok(())
    }
}

fn backend<E: std::fmt::Display>(op: &str) -> impl FnOnce(E) -> StoreError + '_ {
    move |e| StoreError::Backend(format!("{op}: {e}"))
}

#[async_trait::async_trait]
impl ObjectStore for S3Store {
    async fn put(&self, key: &str, data: Bytes) -> Result<()> {
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(data.into())
            .send()
            .await
            .map(|_| ())
            .map_err(backend("put"))
    }

    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes> {
        let mut req = self.client.get_object().bucket(&self.bucket).key(key);
        if let Some(r) = &range {
            if r.start > r.end {
                return Err(StoreError::BadRange {
                    range: r.clone(),
                    len: 0,
                });
            }
            if r.start == r.end {
                return Ok(Bytes::new());
            }
            // HTTP byte ranges are inclusive. A range whose end is past
            // the object's is answered with the bytes to its end: the
            // one contract of every store
            // (`conformance::exercise_ranges_past_the_end`, M4.5b).
            req = req.range(format!("bytes={}-{}", r.start, r.end - 1));
        }
        match req.send().await {
            Ok(out) => {
                let data = out
                    .body
                    .collect()
                    .await
                    .map_err(|e| StoreError::Backend(format!("get body: {e}")))?;
                Ok(data.into_bytes())
            }
            Err(SdkError::ServiceError(e)) if e.err().is_no_such_key() => {
                Err(StoreError::NotFound(key.to_string()))
            }
            // 416: the range begins past the object's end. An answer
            // that cannot change, as `MemoryStore` gives it, and not a
            // backend error that a caller would try again for ever
            // (finding 6 of #203's review). The object's length is not
            // in the answer the SDK hands back; 0 stands for unknown.
            Err(SdkError::ServiceError(e)) if e.raw().status().as_u16() == 416 => {
                Err(StoreError::BadRange {
                    range: range.unwrap_or(0..0),
                    len: 0,
                })
            }
            Err(e) => Err(StoreError::Backend(format!("get: {e}"))),
        }
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        match self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
        {
            Ok(_) => Ok(true),
            Err(SdkError::ServiceError(e)) if e.err().is_not_found() => Ok(false),
            Err(e) => Err(StoreError::Backend(format!("head: {e}"))),
        }
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>> {
        Ok(self
            .list_with_mtime(prefix)
            .await?
            .into_iter()
            .map(|(k, _)| k)
            .collect())
    }

    async fn list_with_mtime(&self, prefix: &str) -> Result<Vec<(String, Option<u64>)>> {
        Ok(self
            .list_sized(prefix)
            .await?
            .into_iter()
            .map(|l| (l.key, l.mtime))
            .collect())
    }

    async fn list_sized(&self, prefix: &str) -> Result<Vec<crate::Listed>> {
        let mut keys = Vec::new();
        let mut cont: Option<String> = None;
        loop {
            let mut req = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(prefix);
            if let Some(token) = &cont {
                req = req.continuation_token(token);
            }
            let out = req.send().await.map_err(backend("list"))?;
            for obj in out.contents() {
                if let Some(k) = obj.key() {
                    let mtime = obj
                        .last_modified()
                        .map(|t| (t.as_secs_f64() * 1000.0) as u64);
                    let size = obj.size().and_then(|s| u64::try_from(s).ok());
                    keys.push(crate::Listed {
                        key: k.to_string(),
                        mtime,
                        size,
                    });
                }
            }
            match out.next_continuation_token() {
                Some(t) => cont = Some(t.to_string()),
                None => break,
            }
        }
        keys.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(keys)
    }

    async fn delete(&self, key: &str) -> Result<()> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map(|_| ())
            .map_err(backend("delete"))
    }

    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String)> {
        match self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
        {
            Ok(out) => {
                let etag = out
                    .e_tag()
                    .ok_or_else(|| StoreError::Backend("get: no etag".into()))?
                    .to_string();
                let data = out
                    .body
                    .collect()
                    .await
                    .map_err(|e| StoreError::Backend(format!("get body: {e}")))?;
                Ok((data.into_bytes(), etag))
            }
            Err(SdkError::ServiceError(e)) if e.err().is_no_such_key() => {
                Err(StoreError::NotFound(key.to_string()))
            }
            Err(e) => Err(StoreError::Backend(format!("get: {e}"))),
        }
    }

    async fn put_if(&self, key: &str, data: Bytes, pre: Precondition) -> Result<String> {
        let mut req = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(data.into());
        req = match &pre {
            Precondition::IfMatch(etag) => req.if_match(etag),
            Precondition::IfNoneMatch => req.if_none_match("*"),
        };
        match req.send().await {
            Ok(out) => out
                .e_tag()
                .map(str::to_string)
                .ok_or_else(|| StoreError::Backend("put: no etag".into())),
            Err(SdkError::ServiceError(e)) => {
                let status = e.raw().status().as_u16();
                // 412 = the precondition lost; 409 = S3's answer when a
                // concurrent conditional create is in flight. Both mean
                // "somebody else got there": re-read and retry.
                if status == 412 || status == 409 {
                    Err(StoreError::PreconditionFailed(key.to_string()))
                } else if status == 501 || status == 400 {
                    // Not-implemented from backends without conditional
                    // support (older MinIO answers 501, some gateways
                    // reject the header outright).
                    Err(StoreError::Unsupported("put_if on this backend"))
                } else {
                    Err(StoreError::Backend(format!("put_if: {status}")))
                }
            }
            Err(e) => Err(StoreError::Backend(format!("put_if: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conformance;
    use crate::meter::KeyKind;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;

    /// The PUTs a [`flaky_s3`] server was sent: each key's bodies'
    /// lengths, in order.
    type Seen = Arc<Mutex<HashMap<String, Vec<usize>>>>;

    /// A server of S3's PUTs on a port of 127.0.0.1 that answers the first
    /// PUT of each path 500 and every later one 200 with an ETag: object
    /// storage that fails a PUT's first attempt, so that the SDK sends
    /// its body again. Its endpoint and what it was sent.
    fn flaky_s3() -> (String, Seen) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let endpoint = format!("http://{}", listener.local_addr().expect("its address"));
        let seen = Seen::default();
        let served = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let seen = Arc::clone(&served);
                std::thread::spawn(move || answer(stream, &seen));
            }
        });
        (endpoint, seen)
    }

    /// Answer the requests of one connection, as [`flaky_s3`] says.
    fn answer(mut stream: TcpStream, seen: &Seen) {
        let mut reader = BufReader::new(stream.try_clone().expect("the stream"));
        loop {
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                return;
            }
            let (mut length, mut expect) = (0usize, false);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let line = line.to_ascii_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                expect |= line.starts_with("expect:");
            }
            if expect {
                let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            }
            let mut body = vec![0; length];
            if reader.read_exact(&mut body).is_err() {
                return;
            }
            let mut words = first.split_whitespace();
            let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
            let path = path.split('?').next().unwrap_or("").to_string();
            let sends = {
                let mut seen = seen.lock().expect("the log");
                let sent = seen.entry(path).or_default();
                sent.push(length);
                sent.len()
            };
            let reply = if method == "PUT" && sends == 1 {
                let body = "<Error><Code>InternalError</Code><Message>once</Message></Error>";
                format!(
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            } else {
                format!("HTTP/1.1 200 OK\r\nETag: \"e{sends}\"\r\nContent-Length: 0\r\n\r\n")
            };
            if stream.write_all(reply.as_bytes()).is_err() {
                return;
            }
        }
    }

    fn kind(key: &str) -> KeyKind {
        if key.contains("/seg/") {
            KeyKind::Segment
        } else if key.ends_with("/refs") {
            KeyKind::Refs
        } else {
            KeyKind::Other
        }
    }

    /// The SDK's resends, counted by an interceptor in the client (M4.1,
    /// the spike of the plan's step 2, test 5): against a server that
    /// fails each PUT's first attempt, a cut view's `put` lands in the
    /// cut's bucket and a lease's `put_if` and a publish's `put` in the
    /// other, each with the body sent again; the offered bytes are
    /// counted once per call; and the meter says the resends are counted
    /// and told apart (`put_sdk_interceptor` 1).
    ///
    /// Plants: the extra attempts dropped (the interceptor counts
    /// nothing, or counts the first attempt too); the tag not passed (a
    /// lease's resend counted in the cut's bucket, in U).
    #[tokio::test]
    async fn the_sdks_resends_are_counted_by_view() {
        let (endpoint, seen) = flaky_s3();
        let meter = Meter::new(kind);
        let store = |view: View| {
            let meter = Arc::clone(&meter);
            let endpoint = endpoint.clone();
            async move {
                let s3 = S3Store::new(&endpoint, "bucket", "key", "secret", "us-east-1", true)
                    .await
                    .counting_resends(Arc::clone(&meter), view);
                meter.view(s3, view)
            }
        };
        let cut = store(View::Cut).await;
        let lease = store(View::Lease).await;
        let publish = store(View::Publish).await;
        cut.put("skynbd/v1/v/seg/a", Bytes::from(vec![1; 1000]))
            .await
            .expect("the segment, its first attempt failed");
        lease
            .put_if(
                "skynbd/v1/v/refs",
                Bytes::from(vec![2; 300]),
                Precondition::IfNoneMatch,
            )
            .await
            .expect("the lease's row, its first attempt failed");
        publish
            .put("skynbd/v1/v/snap/t", Bytes::from(vec![3; 50]))
            .await
            .expect("the manifest, its first attempt failed");
        let f = meter.figures();
        assert_eq!(f.sdk_counting, SdkCounting::Tagged);
        assert_eq!(f.sdk_extra_cut, 0, "staged until the cut closes: {f:?}");
        assert_eq!(f.sdk_extra_not_a_cut, 300 + 50, "{f:?}");
        meter.close(crate::Outcome::Committed { cut: Some(1) });
        let f = meter.figures();
        assert_eq!(f.sdk_extra_cut, 1000, "{f:?}");
        assert_eq!(f.put_bytes, [1000, 0, 0, 300, 50], "offered once per call");
        let seen = seen.lock().expect("the log");
        for (path, body) in [
            ("/bucket/skynbd/v1/v/seg/a", 1000),
            ("/bucket/skynbd/v1/v/refs", 300),
            ("/bucket/skynbd/v1/v/snap/t", 50),
        ] {
            assert_eq!(seen.get(path), Some(&vec![body, body]), "{path}: {seen:?}");
        }
    }

    /// A store whose resends are not counted says so: the flag is 0, and
    /// nothing is in either bucket, whatever the SDK sent again.
    #[tokio::test]
    async fn a_store_that_does_not_count_says_so() {
        let (endpoint, _seen) = flaky_s3();
        let meter = Meter::new(kind);
        let s3 = S3Store::new(&endpoint, "bucket", "key", "secret", "us-east-1", true).await;
        let cut = meter.view(s3, View::Cut);
        cut.put("skynbd/v1/v/seg/a", Bytes::from(vec![1; 10]))
            .await
            .expect("the segment");
        let f = meter.figures();
        assert_eq!(f.sdk_counting, SdkCounting::NotCounted);
        assert_eq!((f.sdk_extra_cut, f.sdk_extra_not_a_cut), (0, 0));
    }

    /// Constructor-only: the default chain resolves credentials lazily
    /// (on first request), so ambient construction needs no env vars,
    /// no credentials, and no network. Guards against a regression that
    /// makes `from_env` block or fail at startup when the environment
    /// is empty — the daemon must still boot and report errors per-op.
    #[tokio::test]
    async fn from_env_constructs_offline() {
        let _store = S3Store::from_env(
            Some("http://127.0.0.1:1"),
            "bucket",
            Some("us-east-1"),
            true,
        )
        .await;
    }

    /// Runs only when SKYNBD_S3_TEST_ENDPOINT is set (CI wires MinIO).
    #[tokio::test]
    async fn s3_conformance_against_live_endpoint() {
        let Ok(endpoint) = std::env::var("SKYNBD_S3_TEST_ENDPOINT") else {
            eprintln!("skipped: SKYNBD_S3_TEST_ENDPOINT not set");
            return;
        };
        let access = std::env::var("AWS_ACCESS_KEY_ID").unwrap_or("minioadmin".into());
        let secret = std::env::var("AWS_SECRET_ACCESS_KEY").unwrap_or("minioadmin".into());
        let store = S3Store::new(
            &endpoint,
            "skynbd-conformance",
            &access,
            &secret,
            "us-east-1",
            true,
        )
        .await;
        store.ensure_bucket().await.unwrap();
        conformance::exercise_object_store(&store).await;
        conformance::exercise_list_sized(&store, true).await;
    }

    /// A range that begins past the object's end is a bad range, as
    /// `MemoryStore` answers it, and not a backend error (finding 6 of
    /// #203's review). Runs only when SKYNBD_S3_TEST_ENDPOINT is set.
    #[tokio::test]
    async fn s3_range_past_the_end_is_a_bad_range() {
        let Ok(endpoint) = std::env::var("SKYNBD_S3_TEST_ENDPOINT") else {
            eprintln!("skipped: SKYNBD_S3_TEST_ENDPOINT not set");
            return;
        };
        let access = std::env::var("AWS_ACCESS_KEY_ID").unwrap_or("minioadmin".into());
        let secret = std::env::var("AWS_SECRET_ACCESS_KEY").unwrap_or("minioadmin".into());
        let store = S3Store::new(
            &endpoint,
            "skynbd-conformance",
            &access,
            &secret,
            "us-east-1",
            true,
        )
        .await;
        store.ensure_bucket().await.unwrap();
        store
            .put("range/ten", Bytes::from_static(b"0123456789"))
            .await
            .unwrap();
        let got = store.get("range/ten", Some(12..14)).await;
        assert!(matches!(got, Err(StoreError::BadRange { .. })), "{got:?}");
    }

    /// Conditional-write conformance against a live endpoint. MinIO has
    /// supported If-None-Match/If-Match PUTs since 2024/2025; backends
    /// without them (SeaweedFS today) answer Unsupported from the probe
    /// and the test reports that instead of failing — the capability is
    /// optional, and skynbdd probes it the same way at startup.
    #[tokio::test]
    async fn s3_conditional_conformance() {
        let Ok(endpoint) = std::env::var("SKYNBD_S3_TEST_ENDPOINT") else {
            eprintln!("skipped: SKYNBD_S3_TEST_ENDPOINT not set");
            return;
        };
        let access = std::env::var("AWS_ACCESS_KEY_ID").unwrap_or("minioadmin".into());
        let secret = std::env::var("AWS_SECRET_ACCESS_KEY").unwrap_or("minioadmin".into());
        let store = S3Store::new(
            &endpoint,
            "skynbd-conditional",
            &access,
            &secret,
            "us-east-1",
            true,
        )
        .await;
        store.ensure_bucket().await.unwrap();
        let _ = store.delete("cond/probe").await;
        match store
            .put_if(
                "cond/probe",
                bytes::Bytes::from_static(b"p"),
                Precondition::IfNoneMatch,
            )
            .await
        {
            Err(StoreError::Unsupported(what)) => {
                eprintln!("skipped: backend lacks conditional writes ({what})");
            }
            Err(e) => panic!("conditional probe failed unexpectedly: {e}"),
            Ok(_) => {
                store.delete("cond/probe").await.unwrap();
                conformance::exercise_conditional_store(&store).await;
            }
        }
    }

    /// WIF conformance (auth design §5; ci.yml `s3-seaweedfs`, rig in
    /// tests/wif/): with only web-identity env vars exported, the ambient
    /// chain must exchange `AWS_WEB_IDENTITY_TOKEN_FILE` via STS
    /// `AssumeRoleWithWebIdentity` before any S3 request can succeed —
    /// unlike `s3_conformance_from_env`, which the chain satisfies from
    /// env keys without ever touching STS.
    #[tokio::test]
    async fn s3_conformance_web_identity() {
        let Ok(endpoint) = std::env::var("SKYNBD_S3_WIF_ENDPOINT") else {
            eprintln!("skipped: SKYNBD_S3_WIF_ENDPOINT not set");
            return;
        };
        assert!(
            std::env::var("AWS_ACCESS_KEY_ID").is_err(),
            "AWS_ACCESS_KEY_ID is set: the chain would resolve env keys \
             and never exercise web identity"
        );
        assert!(
            std::env::var("AWS_WEB_IDENTITY_TOKEN_FILE").is_ok()
                && std::env::var("AWS_ROLE_ARN").is_ok(),
            "web identity env vars missing"
        );
        let store = S3Store::from_env(Some(&endpoint), "skynbd-wif", Some("us-east-1"), true).await;
        store.ensure_bucket().await.unwrap();
        conformance::exercise_object_store(&store).await;
    }

    /// Same live-endpoint gate, but through the ambient-config path: the
    /// default chain must resolve the env credentials CI already exports.
    #[tokio::test]
    async fn s3_conformance_from_env() {
        let Ok(endpoint) = std::env::var("SKYNBD_S3_TEST_ENDPOINT") else {
            eprintln!("skipped: SKYNBD_S3_TEST_ENDPOINT not set");
            return;
        };
        if std::env::var("AWS_ACCESS_KEY_ID").is_err() {
            eprintln!("skipped: AWS_ACCESS_KEY_ID not set (from_env needs ambient creds)");
            return;
        }
        let store = S3Store::from_env(
            Some(&endpoint),
            "skynbd-conformance-env",
            Some("us-east-1"),
            true,
        )
        .await;
        store.ensure_bucket().await.unwrap();
        conformance::exercise_object_store(&store).await;
    }
}
