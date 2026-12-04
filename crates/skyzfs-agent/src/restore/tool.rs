//! What the offline GUID tool (`skyzfs-reguid run`,
//! `contrib/skyzfs-reguid`) printed, read strictly: one line per step,
//! `STEP\tok|failed\t...`. The restore goes on only on a run
//! that ended with exit 0 and printed every step it must, in order, with
//! the new GUID and empty lists of log, cache and spare devices (design
//! §5.4: the agent loads the clone in the kernel only when they are
//! empty).
//!
//! The resolver's lines, `resolver\trefused\tPATH[\tWHY]`, are the guard
//! at work and not a failure: libzpool asks for the original's log,
//! cache and spare devices by the paths in the pool's MOS, and the tool
//! refuses each before it is opened. They are kept for the report. A run
//! whose own leaf was refused does not import, and fails there.

/// What a run of the tool did, where it did what the restore needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The GUIDs of the log devices it removed.
    pub logs_removed: Vec<u64>,
    /// The pool's GUID after the change.
    pub pool_guid: u64,
    /// The paths the tool's resolver refused to open.
    pub refused: Vec<String>,
}

/// The steps a run must print as done, in this order. `log` and
/// `remove-log` come between `aux` and `healthy`, one pair per log
/// device.
const MUST: [&str; 9] = [
    "config", "identity", "import", "state", "aux", "healthy", "reguid", "lists", "export",
];

/// Read the tool's output (`out`) of a run that ended with `status`
/// (`None` where it was killed by a signal), which was asked to give the
/// pool `new_guid` under `new_name`. The error quotes the line that
/// failed, or says what is missing.
pub fn read(
    out: &str,
    status: Option<i32>,
    new_guid: u64,
    new_name: &str,
) -> Result<Report, String> {
    let mut logs_removed = Vec::new();
    let mut logs_seen = 0usize;
    let mut next = 0usize;
    let mut pool_guid = None;
    let mut refused = Vec::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (step, word) = match f.as_slice() {
            [step, word, ..] => (*step, *word),
            _ => return Err(format!("a line the restore does not read: {line:?}")),
        };
        if step == "resolver" && word == "refused" {
            match f.get(2) {
                Some(path) if !path.is_empty() => refused.push(path.to_string()),
                _ => return Err(format!("a line the restore does not read: {line:?}")),
            }
            continue;
        }
        if word != "ok" {
            return Err(format!("the GUID tool: {}", f.join(" ")));
        }
        match step {
            "log" => {
                if MUST.get(next) != Some(&"healthy") {
                    return Err(format!("the GUID tool: a log line out of order: {line:?}"));
                }
                logs_seen += 1;
                continue;
            }
            "remove-log" => {
                let g = field(&f, 2, "guid")?;
                if logs_removed.len() + 1 != logs_seen {
                    return Err(format!(
                        "the GUID tool: a removal with no log line: {line:?}"
                    ));
                }
                logs_removed.push(g);
                continue;
            }
            _ => {}
        }
        if MUST.get(next) != Some(&step) {
            return Err(format!(
                "the GUID tool printed {line:?} where the restore expects {}",
                MUST.get(next).map_or("nothing more", |s| s)
            ));
        }
        match step {
            "import" => {
                if f.get(2) != Some(&format!("name={new_name}").as_str()) {
                    return Err(format!(
                        "the GUID tool imported under another name: {line:?}"
                    ));
                }
            }
            "reguid" => {
                let g = field(&f, 2, "pool_guid")?;
                if g != new_guid {
                    return Err(format!(
                        "the GUID tool gave the pool the GUID {g}, not {new_guid}"
                    ));
                }
                pool_guid = Some(g);
            }
            "lists" => {
                if f[2..] != ["log=0", "cache=0", "spare=0"] {
                    return Err(format!("the GUID tool: {}", f.join(" ")));
                }
            }
            _ => {}
        }
        next += 1;
    }
    if logs_removed.len() != logs_seen {
        return Err("the GUID tool named a log device it did not remove".to_string());
    }
    if next != MUST.len() {
        return Err(format!(
            "the GUID tool ended before its step {} (exit {})",
            MUST[next],
            status.map_or("by a signal".to_string(), |s| s.to_string())
        ));
    }
    match (status, pool_guid) {
        (Some(0), Some(pool_guid)) => Ok(Report {
            logs_removed,
            pool_guid,
            refused,
        }),
        (s, _) => Err(format!(
            "the GUID tool printed every step and ended with exit {}",
            s.map_or("by a signal".to_string(), |s| s.to_string())
        )),
    }
}

fn field(f: &[&str], at: usize, key: &str) -> Result<u64, String> {
    f.get(at)
        .and_then(|v| v.strip_prefix(key))
        .and_then(|v| v.strip_prefix('='))
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("the GUID tool: no {key} in {:?}", f.join("\t")))
}
