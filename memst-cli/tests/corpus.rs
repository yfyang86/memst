//! `memst corpus`: index a folder, search it, and take up changes.

use assert_cmd::Command;
use predicates::prelude::*;

fn memst() -> Command {
    Command::cargo_bin("memst").unwrap()
}

#[test]
fn a_folder_is_indexed_searched_and_indexed_again_without_what_was_removed() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    std::fs::create_dir_all(docs.join("sub")).unwrap();
    std::fs::write(docs.join("harbour.md"), "# Harbour rules\n\nThe harbour master of Port Ellery is Imara Voss.\n").unwrap();
    std::fs::write(docs.join("sub/tides.txt"), "Spring tides at Port Ellery reach four metres.\n").unwrap();
    std::fs::write(docs.join(".hidden.md"), "# Hidden\n\nPort Ellery secret.\n").unwrap();
    let index = dir.path().join("docs.sag");

    memst().args(["corpus", "index"]).arg(&docs).arg("--out").arg(&index).assert().success().stdout(predicate::str::contains("2 files"));
    memst()
        .args(["corpus", "search"])
        .arg(&index)
        .args(["Who is the harbour master of Port Ellery?", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Imara Voss").and(predicate::str::contains("harbour.md")).and(predicate::str::contains("secret").not()));

    std::fs::remove_file(docs.join("harbour.md")).unwrap();
    std::fs::write(docs.join("sub/tides.txt"), "Spring tides at Port Ellery reach five metres.\n").unwrap();
    memst().args(["corpus", "index"]).arg(&docs).arg("--out").arg(&index).assert().success().stdout(predicate::str::contains("0 added, 1 removed, 1 changed"));
    memst().args(["corpus", "search"]).arg(&index).args(["Who is the harbour master of Port Ellery?", "--json"]).assert().success().stdout(predicate::str::contains("Imara").not().and(predicate::str::contains("five metres")));
}

#[test]
fn hops_without_a_judge_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    memst().arg("--store").arg(dir.path()).args(["mcp", "--owner", "alice", "--search", "hops", "history"]).assert().failure().stderr(predicate::str::contains("needs a judge"));
}
