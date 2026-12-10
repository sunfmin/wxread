//! `packaging/release.sh`, run from a copy of the repo's packaging/ in a git
//! repo of its own with a bare origin, against tests/release/stand-in for gh
//! and the build's programs: a cut commits its version and tags it, runs again
//! a run GitHub never gave a runner, and one whose run fails or does not finish
//! takes its tag away again, here and on origin; and the SKILL.md the repo
//! ships.

use std::path::{Path, PathBuf};
use std::process::Command;

const README: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"));
const SKILL: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../skills/wxread/SKILL.md"));

/// What one run of the script did.
struct Ran {
    code: i32,
    /// stdout, then stderr
    said: String,
    /// the argv each stand-in was run with, a line each
    argv: String,
    repo: PathBuf,
    origin: PathBuf,
    _root: tempfile::TempDir,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// `release.sh <args>` in a repo at version 1.2.2, whose `gh run view`
/// answers `views` in turn, with `env`.
fn release(args: &[&str], views: &[&str], env: &[(&str, &str)]) -> Ran {
    let root = tempfile::tempdir().unwrap();
    let (repo, origin, bin, state) = (
        root.path().join("repo"),
        root.path().join("origin.git"),
        root.path().join("bin"),
        root.path().join("state"),
    );
    for d in [repo.join("packaging"), bin.clone(), state.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    std::fs::copy(here.join("../../packaging/release.sh"), repo.join("packaging/release.sh"))
        .unwrap();
    std::fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"1.2.2\"\nedition = \"2024\"\n\n[workspace.dependencies]\nfoo = { version = \"1\" }\n",
    )
    .unwrap();
    std::fs::write(repo.join("Cargo.lock"), "").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\ndist/\n").unwrap();
    for tool in ["gh", "rustup", "cargo", "lipo", "ruby", "arch", "sleep"] {
        std::os::unix::fs::symlink(here.join("tests/release/stand-in"), bin.join(tool)).unwrap();
    }
    let lines: String = views.iter().map(|v| format!("{v}\n")).collect();
    std::fs::write(state.join("views"), lines).unwrap();
    git(root.path(), &["init", "--quiet", "--bare", origin.to_str().unwrap()]);
    git(&origin, &["config", "core.logAllRefUpdates", "always"]);
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "start"]);
    git(&repo, &["remote", "add", "origin", origin.to_str().unwrap()]);
    let log = root.path().join("argv.log");
    let out = Command::new(repo.join("packaging/release.sh"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", root.path())
        .env("FAKE_STATE", &state)
        .env("FAKE_ARGV_LOG", &log)
        .env("GIT_AUTHOR_NAME", "cut")
        .env("GIT_AUTHOR_EMAIL", "cut@example.com")
        .env("GIT_COMMITTER_NAME", "cut")
        .env("GIT_COMMITTER_EMAIL", "cut@example.com")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    Ran {
        code: out.status.code().unwrap_or(-1),
        said: String::from_utf8([out.stdout, out.stderr].concat()).unwrap(),
        argv: std::fs::read_to_string(&log).unwrap_or_default(),
        repo,
        origin,
        _root: root,
    }
}

fn tags(dir: &Path) -> String {
    git(dir, &["tag", "--list"])
}

#[test]
fn a_cut_commits_its_version_tags_it_and_waits_for_the_taps_run() {
    let ran = release(&["cut", "v1.2.3"], &["in_progress ", "completed success"], &[]);
    assert_eq!(ran.code, 0, "{}", ran.said);
    assert!(ran.said.contains("release: wxread v1.2.3 is published"), "{}", ran.said);
    let toml = std::fs::read_to_string(ran.repo.join("Cargo.toml")).unwrap();
    assert!(toml.contains("[workspace.package]\nversion = \"1.2.3\"\n"), "{toml}");
    assert!(toml.contains("foo = { version = \"1\" }"), "only the package's version: {toml}");
    assert_eq!(git(&ran.repo, &["log", "-1", "--format=%s"]), "wxread 1.2.3");
    assert_eq!(git(&ran.repo, &["status", "--porcelain"]), "", "all of it committed");
    // the tag stays on HEAD, here and on origin, for factorium's tag step
    let head = git(&ran.repo, &["rev-parse", "HEAD"]);
    assert_eq!(git(&ran.origin, &["rev-parse", "v1.2.3^{commit}"]), head);
    assert_eq!(git(&ran.repo, &["rev-parse", "v1.2.3^{commit}"]), head);
    assert!(
        ran.argv.contains(
            "gh workflow run release.yml -R sunfmin/homebrew-tap -f repo=wxread -f tag=v1.2.3"
        ),
        "{}",
        ran.argv
    );
    assert!(!ran.argv.contains("gh run cancel"), "{}", ran.argv);
}

/// Built for both arches, each its tag's version, into one universal
/// binary beside the formula the tap fills in: macOS alone (ADR 0001).
#[test]
fn a_build_is_one_universal_binary_of_both_macos_arches_and_a_formula() {
    let ran = release(&["cut", "v1.2.3"], &["completed success"], &[]);
    assert_eq!(ran.code, 0, "{}", ran.said);
    for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        assert!(
            ran.argv.contains(&format!(
                "cargo build --release --locked --quiet -p wxread --target {target}\n"
            )),
            "{}",
            ran.argv
        );
    }
    assert_eq!(ran.argv.matches("cargo build").count(), 2, "{}", ran.argv);
    assert!(ran.argv.contains("lipo -create -output dist/wxread"), "{}", ran.argv);
    let built = Command::new(ran.repo.join("dist/wxread")).arg("--version").output().unwrap();
    assert_eq!(String::from_utf8(built.stdout).unwrap(), "wxread 1.2.3\n");
    let formula = std::fs::read_to_string(ran.repo.join("dist/wxread.rb")).unwrap();
    for line in [
        "  url \"@URL@\"\n",
        "  sha256 \"@SHA256@\"\n",
        "  version \"1.2.3\"\n",
        "  depends_on :macos\n",
        "bin.install \"wxread\"",
        // what the installer cannot do: the keys, read once with sudo
        "sudo wxread keys",
        "wxread keys --help",
        "assert_equal \"wxread #{version}\"",
    ] {
        assert!(formula.contains(line), "{line}: {formula}");
    }
}

const NO_RUNNER: &str = "release: failure: The job was not acquired by Runner of type hosted";

fn dispatches(ran: &Ran) -> usize {
    ran.argv.matches("gh workflow run release.yml").count()
}

#[test]
fn a_run_never_given_a_runner_is_run_again_on_the_same_build_and_tag() {
    let ran = release(
        &["cut", "v1.2.3"],
        &["completed failure", "queued ", "completed failure", "completed success"],
        &[("FAKE_LOST", "42 43")],
    );
    assert_eq!(ran.code, 0, "{}", ran.said);
    assert!(ran.said.contains("release: wxread v1.2.3 is published"), "{}", ran.said);
    assert_eq!(ran.said.matches(NO_RUNNER).count(), 2, "why, of each: {}", ran.said);
    assert_eq!(dispatches(&ran), 3, "{}", ran.argv);
    assert_eq!(ran.argv.matches("cargo build").count(), 2, "built once: {}", ran.argv);
    assert!(!ran.argv.contains("gh run cancel"), "{}", ran.argv);
    // origin's own record of its refs: the tag went out once and stayed
    let pushes = std::fs::read_to_string(ran.origin.join("logs/refs/tags/v1.2.3")).unwrap();
    assert_eq!(pushes.lines().count(), 1, "{pushes}");
}

/// Red at once, its reason printed and its tag taken away: a run whose step
/// failed, and one with no runner that someone cancelled in the queue.
#[test]
fn a_run_that_fails_fails_the_cut_and_takes_its_tag_away() {
    for (state, lost, why) in [
        ("completed failure", "", "release: failure: Process completed with exit code 1.\n"),
        ("completed cancelled", "42", NO_RUNNER),
    ] {
        let views = [state, "completed success"];
        let ran = release(&["cut", "v1.2.3"], &views, &[("FAKE_LOST", lost)]);
        assert_eq!(ran.code, 1, "{}", ran.said);
        assert_eq!(dispatches(&ran), 1, "{}", ran.argv);
        assert!(ran.said.contains(&format!("ended '{state}'\n")), "{}", ran.said);
        assert!(ran.said.contains(why), "{}", ran.said);
        assert!(ran.said.contains("the failed step's log"), "{}", ran.said);
        assert_eq!(tags(&ran.repo), "", "{}", ran.said);
        assert_eq!(tags(&ran.origin), "", "{}", ran.said);
        assert!(!ran.argv.contains("gh run cancel"), "it has ended: {}", ran.argv);
    }
}

#[test]
fn a_run_never_given_a_runner_is_not_run_again_past_the_limit() {
    let env = [("FAKE_LOST", "42"), ("RELEASE_WAIT_LIMIT", "0")];
    let ran = release(&["cut", "v1.2.3"], &["completed failure"], &env);
    assert_eq!(ran.code, 1, "{}", ran.said);
    assert_eq!(dispatches(&ran), 1, "{}", ran.argv);
    let why = "ended 'completed failure'; GitHub gave no runner to run 42\n";
    assert!(ran.said.contains(why), "{}", ran.said);
    assert_eq!(tags(&ran.origin), "", "{}", ran.said);
}

#[test]
fn a_run_unfinished_at_the_limit_is_cancelled_before_the_tag_is_taken_away() {
    let ran = release(&["cut", "v1.2.3"], &["queued "], &[("RELEASE_WAIT_LIMIT", "0")]);
    assert_eq!(ran.code, 1, "{}", ran.said);
    assert!(ran.said.contains("still 'queued '"), "{}", ran.said);
    assert!(ran.argv.contains("gh run cancel 42 -R sunfmin/homebrew-tap"), "{}", ran.argv);
    assert_eq!(tags(&ran.repo), "");
    assert_eq!(tags(&ran.origin), "");
}

#[test]
fn a_version_origin_has_already_is_not_cut_again() {
    let ran = release(&["cut", "v1.2.3"], &["completed success"], &[]);
    assert_eq!(ran.code, 0, "{}", ran.said);
    let again = Command::new(ran.repo.join("packaging/release.sh"))
        .args(["cut", "v1.2.3"])
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert_eq!(again.status.code(), Some(1));
    let said = String::from_utf8_lossy(&again.stderr);
    assert!(said.contains("origin has v1.2.3 already: cut the next version"), "{said}");
    assert_eq!(
        git(&ran.origin, &["rev-parse", "v1.2.3^{commit}"]),
        git(&ran.repo, &["rev-parse", "HEAD"])
    );
}

#[test]
fn a_build_refuses_what_is_not_cargos_version_tag() {
    for (args, refusal) in [
        (&["build", "1.2.2", "out"][..], "'1.2.2' is not a version tag vX.Y.Z"),
        (&["build", "v1.2", "out"][..], "'v1.2' is not a version tag vX.Y.Z"),
        (&["cut", "release"][..], "'release' is not a version tag vX.Y.Z"),
        (&["build", "v1.2.3", "out"][..], "v1.2.3 is not v1.2.2, the version in Cargo.toml"),
        (&["publish"][..], "usage: release.sh build <vX.Y.Z> <outdir> | cut <vX.Y.Z>"),
    ] {
        let ran = release(args, &[], &[]);
        assert_ne!(ran.code, 0, "{args:?}: {}", ran.said);
        assert!(ran.said.contains(refusal), "{args:?}: {}", ran.said);
        assert!(!ran.argv.contains("cargo build"), "{args:?}: nothing is built: {}", ran.argv);
    }
}

#[test]
fn the_readme_gives_the_one_way_a_release_is_made() {
    assert!(README.contains("[`packaging/release.sh`](packaging/release.sh)"), "{README}");
    assert!(README.contains("[`[cut]`](factorium.toml)"), "{README}");
    let workflow = ".github/workflows/release.yml";
    assert!(README.contains(&format!("[`{workflow}`]({workflow})")), "{README}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(root.join(workflow).exists(), "the README's {workflow} is there");
}

#[test]
fn the_shipped_skill_sends_an_agent_to_the_help() {
    let (front, body) = SKILL
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .expect("SKILL.md opens with its front matter");
    assert!(front.lines().any(|line| line == "name: wxread"), "{front}");
    assert!(front.lines().any(|line| line.starts_with("description: ")), "{front}");
    assert!(body.contains("`wxread --help`"), "{body}");
    assert!(
        body.lines().filter(|line| !line.trim().is_empty()).count() <= 6,
        "a few lines: {body}"
    );
    assert!(README.contains("npx skills add sunfmin/wxread"), "the README says how to add it");
}
