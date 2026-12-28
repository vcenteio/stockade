//! The fork's own Claude hook, kept apart from the session hook so upstream changes to
//! that one do not conflict. Runs after the session hook edit on the same settings.

use super::*;

const EVENTS: [&str; 2] = ["Stop", "UserPromptSubmit"];

fn entry(hook_path: &Path) -> Value {
    serde_json_value!({
        "hooks": [{
            "type": "command",
            "command": hook_command(hook_path, None),
            "timeout": 10,
        }],
    })
}

fn is_ours(hook: &Value, hook_path: &Path) -> bool {
    hook_command_variants(hook_path, None)
        .iter()
        .any(|command| is_matching_command_hook(hook, command))
}

pub(crate) fn install(content: &str, settings_path: &Path, hook_path: &Path) -> io::Result<String> {
    let mut updated = content.to_owned();
    for event in EVENTS {
        let mut desired = parse_value(&updated, settings_path)?;
        let hooks = ensure_hooks_object(
            &mut desired,
            settings_path,
            "claude settings",
            "claude settings hooks",
        )?;
        let entries = hooks
            .entry(event)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| {
                io::Error::other(format!("hook entries for {event} must be an array"))
            })?;
        let installed = entries
            .iter()
            .filter_map(|entry| entry.get("hooks").and_then(Value::as_array))
            .flatten()
            .any(|hook| is_ours(hook, hook_path));
        if installed {
            continue;
        }
        let entry = entry(hook_path);
        let text = serde_json::to_string(&entry)?;
        entries.push(entry);

        let next = {
            let root = parse_ast_root_object(&updated, settings_path)?;
            match root.get_object("hooks") {
                None => append_object_property(
                    &updated,
                    &root,
                    "hooks",
                    &format!("{{\"{event}\":[{text}]}}"),
                ),
                Some(hooks) => match hooks.get_array(event) {
                    Some(entries) => append_array_element(&updated, entries, &text),
                    None => append_object_property(&updated, hooks, event, &format!("[{text}]")),
                },
            }
        };
        updated = verify_updated(next, settings_path, &desired)?;
    }
    Ok(updated)
}

pub(crate) fn uninstall(
    content: &str,
    settings_path: &Path,
    hook_path: &Path,
) -> io::Result<String> {
    let mut desired = parse_value(content, settings_path)?;
    let Some(hooks) = hooks_object_if_present(
        &mut desired,
        settings_path,
        "claude settings",
        "claude settings hooks",
    )?
    else {
        return Ok(content.to_owned());
    };
    let commands = hook_command_variants(hook_path, None);
    let mut removed = false;
    for event in EVENTS {
        removed |= remove_value_event_commands(hooks, event, &commands, None)?;
    }
    if !removed {
        return Ok(content.to_owned());
    }

    let root = CstRootNode::parse(content, &strict_parse_options()).map_err(|err| {
        io::Error::other(format!(
            "failed to parse {}: {err}",
            settings_path.display()
        ))
    })?;
    if let Some(hooks) = root
        .value()
        .and_then(|value| value.as_object())
        .and_then(|object| object.get("hooks"))
        .and_then(|property| property.object_value())
    {
        for event in EVENTS {
            remove_event_commands(&hooks, event, &commands, false, &Value::Null)?;
        }
    }
    verify_updated(root.to_string(), settings_path, &desired)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (&'static Path, &'static Path) {
        (
            Path::new("/home/test/.claude/settings.json"),
            Path::new("/home/test/.claude/hooks/stockade-background-jobs.sh"),
        )
    }

    #[test]
    fn install_is_idempotent_and_uninstall_restores_the_original_text() {
        let (settings, hook) = paths();
        for original in [
            "{\"alpha\":1,\"hooks\":{\"SessionStart\":[]}}",
            "{\n  \"hooks\": {\n    \"Stop\": [\n      {\"hooks\": [{\"type\": \"command\", \"command\": \"echo keep\"}]}\n    ],\n    \"Zeta\": []\n  },\n  \"n\": 1e+02\n}\n",
        ] {
            let installed = install(original, settings, hook).unwrap();
            let value: Value = serde_json::from_str(&installed).unwrap();
            for event in EVENTS {
                let entries = value["hooks"][event].as_array().unwrap();
                assert!(is_ours(&entries.last().unwrap()["hooks"][0], hook));
            }
            assert_eq!(install(&installed, settings, hook).unwrap(), installed);

            let removed = uninstall(&installed, settings, hook).unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&removed).unwrap(),
                serde_json::from_str::<Value>(original).unwrap()
            );
            assert_eq!(uninstall(original, settings, hook).unwrap(), original);
        }
    }

    #[test]
    fn install_creates_missing_hooks() {
        let (settings, hook) = paths();
        let value: Value = serde_json::from_str(&install("{}", settings, hook).unwrap()).unwrap();
        assert_eq!(value["hooks"].as_object().unwrap().len(), EVENTS.len());
    }
}
