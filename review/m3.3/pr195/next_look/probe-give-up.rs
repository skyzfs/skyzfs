// Review probe for #195's next look (not for commit). Appended to
// crates/skyzfs-agent/src/plan/tests.rs and run with
//   cargo test -p skyzfs-agent --lib review_probe -- --nocapture

/// REVIEW PROBE (not for commit): a person's give-up with the daemon
/// answering a code the agent does not know, beside one it reads as silence.
#[test]
fn review_probe_a_person_gives_up_on_an_unknown_code() {
    for code in [Code::Ended, Code::NoAnswer, Code::Unrecognized, Code::Busy] {
        for (when, at) in [("before held_until", UNTIL - 1), ("at held_until", UNTIL)] {
            let view = seen().refused(code).looked(SnapSeen::Absent).at(at);
            let got = plan(&by(Person::GiveUp, asked()), &view);
            let unlooked = plan(&by(Person::GiveUp, asked()), &seen().refused(code).at(at));
            println!("REVIEW PROBE give-up {code:?} {when}: looked absent -> {got:?}; not looked -> {unlooked:?}");
        }
    }
}
