#!/usr/bin/env python3
"""The plants of PR #184 (M2.7b-3, `skyzfs-agent forget`) at 748d57a:
A1 to A14 rebuild the author's fourteen from the description; R1 to
R12 are the review's own. Writes plants.json beside this file."""
import json, os

REC = "crates/skyzfs-agent/src/record.rs"
PRG = "crates/skyzfs-agent/src/program.rs"
MAIN = "bins/skyzfs-agent/src/main.rs"
LIB = ["cargo", "test", "-p", "skyzfs-agent", "--lib"]
CLI = ["cargo", "test", "-p", "skyzfs-agent-cli"]
ALL = ["cargo", "test", "-p", "skyzfs-agent", "-p", "skyzfs-agent-cli"]

OTHER_OK = "                Some(Retire::Other) => Ok(self.published.remove(at)),"
RETIRING = "                Some(Retire::Ref | Retire::Members) => Err(NotForgotten::Retiring),"
KEPT = "                None => Err(NotForgotten::Kept),"
LINE = ("    let line = outcome_line(name, &Outcome::Forgotten(FORGOTTEN_BY_A_PERSON.into()));\n"
        "    let _ = out.write_all(line.as_bytes());")

plants = [
    # The author's fourteen.
    ("A1", "a name stopped other kept (refused)", LIB,
     [(REC, OTHER_OK, "                Some(Retire::Other) => Err(NotForgotten::Retiring),")]),
    ("A2", "a name at Retire::Ref forgotten", LIB,
     [(REC, RETIRING,
       "                Some(Retire::Ref) => Ok(self.published.remove(at)),\n"
       "                Some(Retire::Members) => Err(NotForgotten::Retiring),")]),
    ("A3", "a name at Retire::Members forgotten", LIB,
     [(REC, RETIRING,
       "                Some(Retire::Members) => Ok(self.published.remove(at)),\n"
       "                Some(Retire::Ref) => Err(NotForgotten::Retiring),")]),
    ("A4", "a name kept forgotten", LIB,
     [(REC, KEPT, "                None => Ok(self.published.remove(at)),")]),
    ("A5", "given up told as stuck", LIB,
     [(REC, '#[error("given up; `run`\'s retention lets it go after --abandoned-keep-s")]',
       '#[error("stuck: its members\' destroy failed, and `run` tries it again each round")]')]),
    ("A6", "kept told as being retired", LIB,
     [(REC, '#[error("published and kept by `run`\'s retention")]',
       '#[error("published and being retired by `run`\'s retention")]')]),
    ("A7", "the save skipped", LIB,
     [(PRG, "    if let Err(e) = store.save(&record) {",
       "    if let Err(e) = Ok::<(), SaveError>(()) {")]),
    ("A8", "the directory check dropped", LIB,
     [(PRG, "    match std::fs::metadata(dir) {",
       "    match std::fs::metadata(std::path::Path::new(\"/\")) {")]),
    ("A9", "held exits 1", LIB,
     [(PRG, "                OpenError::Held(_) => exit::HELD,",
       "                OpenError::Held(_) => exit::ERROR,")]),
    ("A10", "a corrupt record exits 1", LIB,
     [(PRG, "            return exit::RECORD;", "            return exit::ERROR;")]),
    ("A11", "no record exits 0", LIB,
     [(PRG, "no record\", dir.display());\n            return exit::ERROR;",
       "no record\", dir.display());\n            return exit::PUBLISHED;")]),
    ("A12", "a refusal exits 0", LIB,
     [(PRG, "forget takes only a name stopped `other`\"\n        );\n        return exit::ERROR;",
       "forget takes only a name stopped `other`\"\n        );\n        return exit::PUBLISHED;")]),
    ("A13", "no line printed", LIB,
     [(PRG, LINE,
       "    let line = outcome_line(name, &Outcome::Forgotten(FORGOTTEN_BY_A_PERSON.into()));\n"
       "    let _ = line;")]),
    ("A14", "--name and --dir swapped", LIB,
     [(PRG, "            name: take.required(\"name\")?,\n            dir: take.required(\"dir\")?.into(),",
       "            name: take.required(\"dir\")?,\n            dir: take.required(\"name\")?.into(),")]),
    # The review's own.
    ("R1", "every name stopped other dropped with the one asked", LIB,
     [(REC, OTHER_OK,
       "                Some(Retire::Other) => {\n"
       "                    let p = self.published.remove(at);\n"
       "                    self.published.retain(|q| q.retire != Some(Retire::Other));\n"
       "                    Ok(p)\n"
       "                }")]),
    ("R2", "the record saved on a refusal too (the same bytes)", LIB,
     [(PRG, "    if let Err(why) = record.forget(name) {",
       "    if let Err(why) = record.forget(name) {\n        let _ = store.save(&record);")]),
    ("R3", "the line printed before the save, so also where the save fails", LIB,
     [(PRG, "    if let Err(e) = store.save(&record) {",
       "    let _ = out.write_all(outcome_line(name, &Outcome::Forgotten(FORGOTTEN_BY_A_PERSON.into())).as_bytes());\n"
       "    if let Err(e) = store.save(&record) {"),
      (PRG, LINE,
       "    let line = outcome_line(name, &Outcome::Forgotten(FORGOTTEN_BY_A_PERSON.into()));\n"
       "    let _ = line;")]),
    ("R4", "the binary's forget with standard output and error swapped", CLI,
     [(MAIN, "program::forget(&dir, &name, &mut io::stdout(), &mut io::stderr())",
       "program::forget(&dir, &name, &mut io::stderr(), &mut io::stdout())")]),
    ("R5", "the binary's forget prints the record instead", CLI,
     [(MAIN, "            program::forget(&dir, &name, &mut io::stdout(), &mut io::stderr())",
       "            { let _ = name; dump(&dir) }")]),
    ("R6", "the usage's forget line dropped", ALL,
     [(PRG, "  skyzfs-agent record  --dir DIR\n  skyzfs-agent forget  --name T --dir DIR\nwhere:",
       "  skyzfs-agent record  --dir DIR\nwhere:")]),
    ("R7", "the usage's forget exit line dropped", ALL,
     [(PRG, "      skyzfsd's codes);\n      forget: 0 forgotten, 1 not (the name not stopped other, or no\n      record), 6 record corrupt, 8 as above\";",
       "      skyzfsd's codes)\";")]),
    ("R8", "a name under way read as given up or absent", LIB,
     [(REC, "        Err(if self.publish(name).is_some() {", "        Err(if false {")]),
    ("R9", "a save's corrupt refusal exits 1 (not 6)", LIB,
     [(PRG, "            SaveError::Corrupt(_) => exit::RECORD,", "            SaveError::Corrupt(_) => exit::ERROR,")]),
    ("R10", "the refusal on standard output", LIB,
     [(PRG, "        let _ = writeln!(\n            err,\n            \"skyzfs-agent: forget {name}: {why}; forget takes only a name stopped `other`\"",
       "        let _ = writeln!(\n            out,\n            \"skyzfs-agent: forget {name}: {why}; forget takes only a name stopped `other`\"")]),
    ("R11", "the name stopped other removed and another name's retirement cleared", LIB,
     [(REC, OTHER_OK,
       "                Some(Retire::Other) => {\n"
       "                    let p = self.published.remove(at);\n"
       "                    for q in &mut self.published {\n"
       "                        if q.retire == Some(Retire::Ref) { q.retire = None; }\n"
       "                    }\n"
       "                    Ok(p)\n"
       "                }")]),
    ("R12", "the stuck check removed (a stuck name read as absent)", LIB,
     [(REC, "        } else if self.stuck.iter().any(|s| s.name == name) {\n            NotForgotten::Stuck",
       "        } else if false {\n            NotForgotten::Stuck")]),
]

out = [{"id": i, "what": w, "cmd": c, "edits": [list(e) for e in ed]} for i, w, c, ed in plants]
here = os.path.dirname(os.path.abspath(__file__))
json.dump(out, open(os.path.join(here, "plants.json"), "w"), indent=1)
print(len(out), "plants")
