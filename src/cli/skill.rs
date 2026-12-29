//! `stockade skill update`: brings the installed agent skills to this binary's version.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Command;

/// The same variable and defaults as scripts/fork/install.sh.
const SKILL_DIRS_ENV_VAR: &str = "STOCKADE_SKILL_DIRS";

const SKILLS: [(&str, &str); 2] = [
    ("stockade", crate::SKILL),
    ("stockade-steps", super::steps::SKILL),
];

const INSTALLED: &str = "installed agent skill:";

/// Agents rarely load the steps skill on their own, so their instructions have to name it.
/// scripts/fork/install.sh prints the same advice.
const STEPS_ADVICE: [&str; 3] = [
    "to have agents follow a project's STEPS.md from the first task, add this line to their global",
    "instructions (~/.claude/CLAUDE.md for Claude Code) or to the project's AGENTS.md or CLAUDE.md:",
    "  When a project has a STEPS.md, follow its steps for every task and report them with the stockade-steps skill.",
];

pub(crate) fn command() -> Command {
    Command::new("skill")
        .about("Manage the installed agent skills")
        .subcommand(
            Command::new("update").about("Update the installed agent skills to this version"),
        )
}

pub(super) fn run_skill_command(args: &[String]) -> io::Result<i32> {
    if args != ["update"] {
        eprintln!("usage: stockade skill update");
        return Ok(2);
    }
    let report = update_in(&skill_dirs());
    for line in report.lines_with_advice() {
        println!("{line}");
    }
    if !report.found {
        // On stderr, because `stockade update` repeats what this prints about changes.
        eprintln!("no installed stockade skills found; the install script adds them");
    } else if report.lines.is_empty() {
        eprintln!("agent skills are up to date");
    }
    Ok(i32::from(report.failed))
}

/// For `stockade update`, which has nothing to say when no skill is installed or changes.
pub(crate) fn update_installed_skills() {
    for line in update_in(&skill_dirs()).lines_with_advice() {
        eprintln!("{line}");
    }
}

#[derive(Default)]
struct Report {
    found: bool,
    failed: bool,
    steps_skill_is_new: bool,
    lines: Vec<String>,
}

impl Report {
    fn lines_with_advice(&self) -> impl Iterator<Item = &str> {
        let global = std::env::var_os("HOME")
            .and_then(|home| fs::read_to_string(Path::new(&home).join(".claude/CLAUDE.md")).ok())
            .unwrap_or_default();
        let show = self.steps_skill_is_new && !global.contains("stockade-steps");
        self.lines
            .iter()
            .map(String::as_str)
            .chain(STEPS_ADVICE.into_iter().filter(move |_| show))
    }
}

fn skill_dirs() -> Vec<PathBuf> {
    if let Some(dirs) = std::env::var_os(SKILL_DIRS_ENV_VAR) {
        return std::env::split_paths(&dirs)
            .filter(|dir| !dir.as_os_str().is_empty())
            .collect();
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    vec![home.join(".claude/skills"), home.join(".agents/skills")]
}

/// Directories without any stockade skill are left alone: the user may not want them there.
fn update_in(dirs: &[PathBuf]) -> Report {
    let mut report = Report::default();
    let mut seen = Vec::new();
    for dir in dirs {
        // ~/.agents/skills is often a link to ~/.claude/skills.
        let Ok(dir) = dir.canonicalize() else {
            continue;
        };
        if seen.contains(&dir) {
            continue;
        }
        seen.push(dir.clone());
        if !SKILLS
            .iter()
            .any(|(name, _)| dir.join(name).join("SKILL.md").is_file())
        {
            continue;
        }
        report.found = true;
        for (name, content) in SKILLS {
            let path = dir.join(name).join("SKILL.md");
            match write_skill(&path, content) {
                Ok(None) => {}
                Ok(Some(change)) => {
                    report.steps_skill_is_new |= name == "stockade-steps" && change == INSTALLED;
                    report.lines.push(format!("{change} {}", path.display()));
                }
                Err(error) => {
                    report.failed = true;
                    report.lines.push(format!(
                        "could not update the agent skill {}: {error}",
                        path.display()
                    ));
                }
            }
        }
    }
    report
}

fn write_skill(path: &Path, content: &str) -> io::Result<Option<&'static str>> {
    let previous = match fs::read(path) {
        Ok(previous) if previous == content.as_bytes() => return Ok(None),
        Ok(previous) => Some(previous),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    // Follow a linked skill instead of replacing the link.
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let dir = target
        .parent()
        .ok_or_else(|| io::Error::other("skill path has no directory"))?;
    fs::create_dir_all(dir)?;
    if let Some(previous) = &previous {
        // The old text may hold the user's own edits.
        fs::write(dir.join("SKILL.md.bak"), previous)?;
    }
    let staged = dir.join(format!(".SKILL.md.new.{}", std::process::id()));
    fs::write(&staged, content)
        .and_then(|()| fs::rename(&staged, &target))
        .inspect_err(|_| {
            let _ = fs::remove_file(&staged);
        })?;
    Ok(Some(if previous.is_some() {
        "updated agent skill (old one kept as SKILL.md.bak):"
    } else {
        INSTALLED
    }))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stockade-skill-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn refreshes_an_old_skill_keeps_its_text_and_adds_the_missing_one() {
        let root = test_dir("refresh");
        let skills = root.join("claude");
        fs::create_dir_all(skills.join("stockade")).unwrap();
        fs::write(skills.join("stockade/SKILL.md"), "old text").unwrap();
        let link = root.join("agents");
        std::os::unix::fs::symlink(&skills, &link).unwrap();

        let report = update_in(&[skills.clone(), link]);

        assert!(report.found && !report.failed && report.steps_skill_is_new);
        assert_eq!(report.lines.len(), 2, "{:?}", report.lines);
        for (name, content) in SKILLS {
            assert_eq!(
                fs::read_to_string(skills.join(name).join("SKILL.md")).unwrap(),
                content
            );
        }
        assert_eq!(
            fs::read_to_string(skills.join("stockade/SKILL.md.bak")).unwrap(),
            "old text"
        );
        let again = update_in(std::slice::from_ref(&skills));
        assert!(again.lines.is_empty() && !again.steps_skill_is_new);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn leaves_directories_without_a_stockade_skill_alone() {
        let root = test_dir("absent");
        fs::create_dir_all(root.join("other")).unwrap();

        let report = update_in(&[root.clone(), root.join("missing")]);

        assert!(!report.found && report.lines.is_empty());
        assert!(!root.join("stockade").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_linked_skill_file_stays_a_link() {
        let root = test_dir("link");
        let source = root.join("dotfiles");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("mine.md"), "old").unwrap();
        fs::create_dir_all(root.join("skills/stockade")).unwrap();
        let path = root.join("skills/stockade/SKILL.md");
        std::os::unix::fs::symlink(source.join("mine.md"), &path).unwrap();

        update_in(&[root.join("skills")]);

        assert!(path.symlink_metadata().unwrap().is_symlink());
        assert_eq!(
            fs::read_to_string(source.join("mine.md")).unwrap(),
            crate::SKILL
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_install_script_and_the_readme_give_the_same_line() {
        let line = STEPS_ADVICE[2].trim();
        assert!(include_str!("../../scripts/fork/install.sh").contains(line));
        assert!(include_str!("../../README.md").contains(line));
    }
}
