//! `STEPS.md`: the steps a project asks its agents to follow.
//!
//! Every `## ` heading is a step and the text below it tells the agent what to do there.
//! Anything before the first one is for people and is ignored.
//!
//! `STEPS.local.md`, next to it, holds steps of one user. Its steps say where they go with a
//! first line such as `After: Tests` or `Before: Plan`, and otherwise come last.

use std::path::{Path, PathBuf};

pub(crate) const STEPS_FILE: &str = "STEPS.md";
pub(crate) const LOCAL_STEPS_FILE: &str = "STEPS.local.md";
pub(crate) const MAX_STEPS: usize = 50;
pub(crate) const MAX_NAME_CHARS: usize = 60;
pub(crate) const MAX_DETAILS_CHARS: usize = 4000;
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepDefinition {
    pub(crate) name: String,
    pub(crate) details: String,
}

/// The directory with the steps for work in `cwd`: the closest one up to the root of its git checkout.
/// Outside a checkout only `cwd` counts, so a file in a home directory applies to nothing else.
pub(crate) fn find(cwd: &Path) -> Option<PathBuf> {
    let root = cwd.ancestors().find(|dir| dir.join(".git").exists());
    for dir in cwd.ancestors() {
        if [STEPS_FILE, LOCAL_STEPS_FILE]
            .iter()
            .any(|name| dir.join(name).is_file())
        {
            return Some(dir.to_owned());
        }
        if root.is_none_or(|root| root == dir) {
            break;
        }
    }
    None
}

/// The project's steps in `dir` with the user's own among them, and the main file.
pub(crate) fn read(dir: &Path) -> Result<(PathBuf, Vec<StepDefinition>), String> {
    let (shared, local) = (dir.join(STEPS_FILE), dir.join(LOCAL_STEPS_FILE));
    if !local.is_file() {
        let steps = read_file(&shared)?;
        return Ok((shared, steps));
    }
    let own = read_file(&local)?;
    if !shared.is_file() {
        let steps = merge(Vec::new(), own);
        return Ok((
            local.clone(),
            steps.map_err(|error| format!("{}: {error}", local.display()))?,
        ));
    }
    let steps =
        merge(read_file(&shared)?, own).map_err(|error| format!("{}: {error}", local.display()))?;
    Ok((shared, steps))
}

/// Put the user's `own` steps where they ask to be. Several that name the same step keep the
/// order they are written in.
fn merge(
    mut steps: Vec<StepDefinition>,
    own: Vec<StepDefinition>,
) -> Result<Vec<StepDefinition>, String> {
    // The name of the step each one was put after.
    let mut placed: Vec<(String, String)> = Vec::new();
    for mut step in own {
        if steps.iter().any(|other| same_name(&other.name, &step.name)) {
            return Err(format!("the project already has a step \"{}\"", step.name));
        }
        let place = take_place(&mut step.details);
        let find = |steps: &[StepDefinition], name: &str| {
            steps
                .iter()
                .position(|other| same_name(&other.name, name))
                .ok_or_else(|| format!("\"{}\" refers to an unknown step \"{name}\"", step.name))
        };
        let index = match &place {
            None => steps.len(),
            Some(Place::Before(name)) => find(&steps, name)?,
            Some(Place::After(name)) => {
                let mut index = find(&steps, name)? + 1;
                while steps.get(index).is_some_and(|next| {
                    placed
                        .iter()
                        .any(|(own, after)| *own == next.name && same_name(after, name))
                }) {
                    index += 1;
                }
                placed.push((step.name.clone(), name.clone()));
                index
            }
        };
        steps.insert(index, step);
    }
    if steps.len() > MAX_STEPS {
        return Err(format!("there are more than {MAX_STEPS} steps in all"));
    }
    Ok(steps)
}

enum Place {
    After(String),
    Before(String),
}

/// Take the line that places a step out of its instructions.
fn take_place(details: &mut String) -> Option<Place> {
    let (line, rest) = details.split_once('\n').unwrap_or((details, ""));
    let (key, name) = line.split_once(':')?;
    let name = clean_name(name);
    let place = match key.trim().to_ascii_lowercase().as_str() {
        "after" => Place::After(name),
        "before" => Place::Before(name),
        _ => return None,
    };
    *details = rest.trim_start().to_owned();
    Some(place)
}

fn read_file(path: &Path) -> Result<Vec<StepDefinition>, String> {
    let describe = |error: std::io::Error| format!("cannot read {}: {error}", path.display());
    let size = std::fs::metadata(path).map_err(describe)?.len();
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "{} is too large ({size} bytes, the limit is {MAX_FILE_BYTES})",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path).map_err(describe)?;
    parse(&text).map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn parse(text: &str) -> Result<Vec<StepDefinition>, String> {
    let mut steps: Vec<StepDefinition> = Vec::new();
    let mut fence: Option<String> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        if fence.is_none() {
            if let Some(heading) = line.strip_prefix("## ") {
                let name = clean_name(strip_number(heading.trim().trim_end_matches('#').trim()));
                if name.is_empty() {
                    return Err("a step heading has no name".into());
                }
                if steps.iter().any(|step| same_name(&step.name, &name)) {
                    return Err(format!("the step \"{name}\" appears twice"));
                }
                if steps.len() == MAX_STEPS {
                    return Err(format!("there are more than {MAX_STEPS} steps"));
                }
                steps.push(StepDefinition {
                    name,
                    details: String::new(),
                });
                continue;
            }
        }
        fence = next_fence(fence, line);
        if let Some(step) = steps.last_mut() {
            step.details.push_str(line);
            step.details.push('\n');
        }
    }
    if steps.is_empty() {
        return Err("it has no steps; each step is a \"## \" heading".into());
    }
    for step in &mut steps {
        step.details = clean_details(&step.details);
    }
    Ok(steps)
}

pub(crate) fn same_name(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// A single line without control characters: names are drawn in the sidebar, and a project
/// file must not be able to send escape sequences to the terminal.
pub(crate) fn clean_name(name: &str) -> String {
    let visible: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(MAX_NAME_CHARS).collect();
    short.trim_end().to_owned()
}

pub(crate) fn clean_details(details: &str) -> String {
    details
        .trim()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(MAX_DETAILS_CHARS)
        .collect()
}

/// "2. Tests" is the step "Tests": its position already gives the number.
fn strip_number(name: &str) -> &str {
    let rest = name.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == name.len() {
        return name;
    }
    rest.strip_prefix(['.', ')'])
        .map(str::trim_start)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
}

/// The code fence open after `line`, so that "## " inside a code block is not a step.
fn next_fence(open: Option<String>, line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let marker = match trimmed.chars().next() {
        Some(c @ ('`' | '~')) => trimmed.chars().take_while(|next| *next == c).collect(),
        _ => String::new(),
    };
    match open {
        Some(open) => {
            let closes = marker.starts_with(&open) && trimmed.trim_end() == marker;
            (!closes).then_some(open)
        }
        None => (marker.len() >= 3).then_some(marker),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        parse(text)
            .unwrap()
            .into_iter()
            .map(|step| step.name)
            .collect()
    }

    #[test]
    fn headings_are_steps_and_the_text_below_them_the_instructions() {
        let steps = parse(
            "# Workflow\nIntro.\n\n## 1. Plan\nWrite it.\n\n### Notes\nShort.\n\n## Tests ##\n",
        )
        .unwrap();
        assert_eq!(steps[0].name, "Plan");
        assert_eq!(steps[0].details, "Write it.\n\n### Notes\nShort.");
        assert_eq!(steps[1].name, "Tests");
        assert_eq!(steps[1].details, "");
    }

    #[test]
    fn numbers_that_belong_to_the_name_stay() {
        assert_eq!(names("## 2FA\n## 2) Ship\n## 3.\n"), ["2FA", "Ship", "3."]);
    }

    #[test]
    fn headings_inside_code_blocks_are_text() {
        let text = "## Plan\n````md\n```\n## Not a step\n````\n## Tests\n~~~\n## No\n~~~\n";
        assert_eq!(names(text), ["Plan", "Tests"]);
    }

    #[test]
    fn escape_sequences_never_reach_the_terminal() {
        let steps = parse("## Plan\u{1b}[31m\u{7}\nDo\u{1b}]0;x\u{7} it\n").unwrap();
        assert_eq!(steps[0].name, "Plan [31m");
        assert_eq!(steps[0].details, "Do]0;x it");
    }

    #[test]
    fn files_that_cannot_be_followed_say_why() {
        assert!(parse("just text").unwrap_err().contains("no steps"));
        assert!(parse("## Plan\n## plan\n").unwrap_err().contains("twice"));
        assert!(parse("## \u{7}\n").unwrap_err().contains("no name"));
        let many = "## a\n".to_owned()
            + &(0..MAX_STEPS)
                .map(|n| format!("## s{n}\n"))
                .collect::<String>();
        assert!(parse(&many).unwrap_err().contains("more than"));
    }

    #[test]
    fn personal_steps_go_where_they_ask() {
        let dir = super::super::test_dir("local");
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        let read = || {
            let (file, steps) = read(&dir)?;
            let names: Vec<_> = steps.iter().map(|step| step.name.clone()).collect();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            Ok::<_, String>((name, names.join(" "), steps))
        };
        write(LOCAL_STEPS_FILE, "## Mine\n");
        assert_eq!(read().unwrap().0, LOCAL_STEPS_FILE);

        write(STEPS_FILE, "## Plan\n## Code\n## Tests\n");
        write(
            LOCAL_STEPS_FILE,
            "## Bench\nafter: code\n\nRun it.\n## Lint\nAfter: Code\n## Read\nBefore: Plan\n## Note\nWhen: done\n",
        );
        let (file, names, steps) = read().unwrap();
        assert_eq!(file, STEPS_FILE);
        assert_eq!(names, "Read Plan Code Bench Lint Tests Note");
        assert_eq!(steps[3].details, "Run it.");
        assert_eq!(steps[6].details, "When: done");

        write(LOCAL_STEPS_FILE, "## Bench\nAfter: Deploy\n");
        assert!(read().unwrap_err().contains("unknown step \"Deploy\""));
        write(LOCAL_STEPS_FILE, "## plan\n");
        assert!(read().unwrap_err().contains("already has a step"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_closest_file_up_to_the_checkout_root_applies() {
        let dir = super::super::test_dir("find");
        let repo = dir.join("repo");
        let nested = repo.join("app/src");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(dir.join(STEPS_FILE), "## Outside\n").unwrap();
        // No checkout: the parent's file is somebody else's.
        assert_eq!(find(&nested), None);
        std::fs::create_dir(repo.join(".git")).unwrap();
        assert_eq!(find(&nested), None);
        std::fs::write(repo.join(STEPS_FILE), "## Plan\n").unwrap();
        assert_eq!(find(&nested), Some(repo.clone()));
        std::fs::write(repo.join("app").join(LOCAL_STEPS_FILE), "## App\n").unwrap();
        assert_eq!(find(&nested), Some(repo.join("app")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
