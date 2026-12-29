//! `STEPS.md`: the steps a project asks its agents to follow.
//!
//! Every `## ` heading is a step and the text below it tells the agent what to do there.
//! Anything before the first one is for people and is ignored.

use std::path::{Path, PathBuf};

pub(crate) const STEPS_FILE: &str = "STEPS.md";
pub(crate) const MAX_STEPS: usize = 50;
pub(crate) const MAX_NAME_CHARS: usize = 60;
pub(crate) const MAX_DETAILS_CHARS: usize = 4000;
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepDefinition {
    pub(crate) name: String,
    pub(crate) details: String,
}

/// The steps file for work in `cwd`: the closest one up to the root of its git checkout.
/// Outside a checkout only `cwd` counts, so a file in a home directory applies to nothing else.
pub(crate) fn find(cwd: &Path) -> Option<PathBuf> {
    let root = cwd.ancestors().find(|dir| dir.join(".git").exists());
    for dir in cwd.ancestors() {
        let file = dir.join(STEPS_FILE);
        if file.is_file() {
            return Some(file);
        }
        if root.is_none_or(|root| root == dir) {
            break;
        }
    }
    None
}

pub(crate) fn read(path: &Path) -> Result<Vec<StepDefinition>, String> {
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
        assert_eq!(find(&nested), Some(repo.join(STEPS_FILE)));
        std::fs::write(repo.join("app").join(STEPS_FILE), "## App\n").unwrap();
        assert_eq!(find(&nested), Some(repo.join("app").join(STEPS_FILE)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
