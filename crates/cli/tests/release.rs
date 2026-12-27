//! Check the tap's build and formula with stand-ins for the build tools,
//! and the release instructions and shipped skill.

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
    _root: tempfile::TempDir,
}

const BUILD: &[&str] = &["build", "v1.2.3", "dist"];

fn release(args: &[&str]) -> Ran {
    release_with(env!("CARGO_PKG_DESCRIPTION"), true, args)
}

/// `release`, the cli's description `desc`, the agent skill there if `skill`.
fn release_with(desc: &str, skill: bool, args: &[&str]) -> Ran {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let bin = root.path().join("bin");
    std::fs::create_dir_all(repo.join("packaging")).unwrap();
    std::fs::create_dir(&bin).unwrap();
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    std::fs::copy(here.join("../../packaging/release.sh"), repo.join("packaging/release.sh"))
        .unwrap();
    std::fs::write(repo.join("Cargo.toml"), "[workspace.package]\nversion = \"1.2.3\"\n").unwrap();
    std::fs::create_dir_all(repo.join("crates/cli")).unwrap();
    let cli = format!("[package]\nname = \"wxread\"\ndescription = \"{desc}\"\n");
    std::fs::write(repo.join("crates/cli/Cargo.toml"), cli).unwrap();
    if skill {
        std::fs::create_dir_all(repo.join("skills/wxread")).unwrap();
        std::fs::write(repo.join("skills/wxread/SKILL.md"), SKILL).unwrap();
    }
    std::fs::create_dir(repo.join("dist")).unwrap();
    std::fs::write(repo.join("dist/keep"), "").unwrap();
    for tool in ["rustup", "cargo", "lipo", "ruby", "arch"] {
        std::os::unix::fs::symlink(here.join("tests/release/stand-in"), bin.join(tool)).unwrap();
    }
    let log = root.path().join("argv.log");
    let out = Command::new(repo.join("packaging/release.sh"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", root.path())
        .env("FAKE_ARGV_LOG", &log)
        .output()
        .unwrap();
    Ran {
        code: out.status.code().unwrap_or(-1),
        said: String::from_utf8([out.stdout, out.stderr].concat()).unwrap(),
        argv: std::fs::read_to_string(&log).unwrap_or_default(),
        repo,
        _root: root,
    }
}

#[test]
fn a_build_is_one_universal_binary_of_both_macos_arches_and_a_formula() {
    let ran = release(BUILD);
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
    assert!(ran.repo.join("dist/keep").exists(), "preserve the caller's output directory");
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
    // the desc's one home is this crate's description; the skill makes it an
    // agent's tool
    let desc = format!("  desc \"{}\"\n", env!("CARGO_PKG_DESCRIPTION"));
    assert!(formula.contains(&desc), "{desc}: {formula}");
    assert_eq!(formula.lines().filter(|l| *l == "# audience: agent").count(), 1, "{formula}");
}

#[test]
fn a_repo_without_its_agent_skill_writes_no_audience_marker() {
    let ran = release_with("Does a thing", false, BUILD);
    assert_eq!(ran.code, 0, "{}", ran.said);
    let formula = std::fs::read_to_string(ran.repo.join("dist/wxread.rb")).unwrap();
    assert!(!formula.contains("# audience"), "{formula}");
}

/// One standard for every formula's desc: what the tool does, in at most 80
/// characters, not its name, not a binary or a command parser, no period.
#[test]
fn the_dry_run_refuses_a_desc_the_tap_does_not_take() {
    let long = "a".repeat(81);
    for (desc, why) in [
        ("The x binary: parses a command", "says 'binary'"),
        ("Parses a command line", "says 'parses a command'"),
        ("", "is empty"),
        ("wxread reads WeChat", "starts with the tool's name, wxread"),
        ("Reads WeChat.", "ends with a period"),
        (long.as_str(), "is over 80 characters"),
    ] {
        let ran = release(&["desc", desc]);
        assert_eq!(ran.code, 1, "{desc}: {}", ran.said);
        assert!(ran.said.contains(&format!("the desc '{desc}' {why}")), "{desc}: {}", ran.said);
        let built = release_with(desc, true, BUILD);
        assert_eq!(built.code, 1, "{desc}: {}", built.said);
        assert!(built.said.contains(why), "{desc}: {}", built.said);
        assert!(!built.argv.contains("cargo build"), "{desc}: {}", built.argv);
    }
    let ran = release(&["desc"]);
    assert_eq!(ran.code, 0, "{}", ran.said);
    assert_eq!(ran.said, format!("{}\n", env!("CARGO_PKG_DESCRIPTION")));
}

#[test]
fn a_build_refuses_what_is_not_cargos_version_tag() {
    for (args, refusal) in [
        (&["build", "1.2.2", "out"][..], "'1.2.2' is not a version tag vX.Y.Z"),
        (&["build", "v1.2", "out"][..], "'v1.2' is not a version tag vX.Y.Z"),
        (&["build", "v1.2.4", "out"][..], "v1.2.4 is not v1.2.3, the version in Cargo.toml"),
        (&["build"][..], "usage: release.sh build <vX.Y.Z> <outdir> | desc [<text>]\n"),
    ] {
        let ran = release(args);
        assert_ne!(ran.code, 0, "{args:?}: {}", ran.said);
        assert!(ran.said.contains(refusal), "{args:?}: {}", ran.said);
        assert!(!ran.argv.contains("cargo build"), "{args:?}: nothing is built: {}", ran.argv);
    }
}

#[test]
fn the_readme_gives_the_one_way_a_release_is_made() {
    assert!(README.contains("[`packaging/release.sh`](packaging/release.sh)"), "{README}");
    assert!(README.contains("Only when the owner asks"), "{README}");
    let (_, plan) = README.split_once("`sendoff plan wxread`").expect("plan wxread first");
    let (review, _) = plan.split_once("`sendoff run <plan id>`").expect("run the reviewed plan");
    assert!(review.contains("Review"), "{README}");
    assert!(README.contains("https://github.com/sunfmin/homebrew-tap"), "{README}");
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
