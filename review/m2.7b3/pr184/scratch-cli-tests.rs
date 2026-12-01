
/// Review of #184 (scratch, appended to
/// `bins/skyzfs-agent/tests/program.rs`; not product code): `forget`
/// through the binary. The line on standard output, the refusal on
/// standard error, 8 while another agent holds the directory (kills R4,
/// R5).
#[test]
fn review184_forget_through_the_binary() {
    use skyzfs_agent::record::{Member, Published, Record, Retire, Store};
    let top = tempfile::tempdir().expect("tmp");
    let dir = top.path().join("agent");
    let name = "skz-20261125T005300Z";
    let record = Record {
        published: vec![Published {
            name: name.into(),
            commit: [0xc1; 32],
            group: 30,
            members: vec![Member {
                name: "tank".into(),
                snapshot_guid: 1,
            }],
            at_ms: 1,
            retire: Some(Retire::Other),
        }],
        ..Record::new([0x0f; 16])
    };
    Store::open(&dir).expect("opened").save(&record).expect("saved");
    let d = dir.display().to_string();
    {
        let _held = Store::open(&dir).expect("held");
        let out = agent(&["forget", "--name", name, "--dir", &d], None);
        assert_eq!(out.status.code(), Some(8), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), "");
    }
    let out = agent(&["forget", "--name", name, "--dir", &d], None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(text(&out.stdout).starts_with(&format!("forgotten {name} (")));
    assert_eq!(text(&out.stderr), "");
    let out = agent(&["forget", "--name", name, "--dir", &d], None);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("not in the record"));
}
