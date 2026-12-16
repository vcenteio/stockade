//! Fork-only: `HERDR_*` aliases for plugin processes.
//!
//! stockade renames the process-identity variables it exports (see
//! `scripts/fork/apply-rename.sh`) so it never shares them with an installed
//! herdr. Plugins written for upstream herdr read the old names, so plugin
//! processes (and only those) also receive the old names, with the same values.
//!
//! This file is excluded from the rename script: the `HERDR_*` names below are
//! the point of it.

/// `(stockade name, upstream name)`.
const ALIASES: [(&str, &str); 6] = [
    ("STOCKADE_ENV", "HERDR_ENV"),
    ("STOCKADE_SOCKET_PATH", "HERDR_SOCKET_PATH"),
    ("STOCKADE_BIN_PATH", "HERDR_BIN_PATH"),
    ("STOCKADE_WORKSPACE_ID", "HERDR_WORKSPACE_ID"),
    ("STOCKADE_TAB_ID", "HERDR_TAB_ID"),
    ("STOCKADE_PANE_ID", "HERDR_PANE_ID"),
];

/// The upstream identity family. These name another product's panes and
/// sockets and mean nothing to stockade.
const IDENTITY_KEYS: [&str; 8] = [
    "HERDR_ENV",
    "HERDR_SOCKET_PATH",
    "HERDR_CLIENT_SOCKET_PATH",
    "HERDR_SESSION",
    "HERDR_PANE_ID",
    "HERDR_TAB_ID",
    "HERDR_WORKSPACE_ID",
    "HERDR_BIN_PATH",
];

/// Drop the upstream identity variables from this process's environment.
///
/// A stockade started inside a herdr pane inherits that pane's identity. Left
/// in place it would flow into every pane and plugin stockade spawns, so an
/// agent with herdr hooks installed would report into the outer herdr pane.
/// Call once at startup, before anything is spawned. Plugin processes get the
/// upstream names back explicitly through [`add_herdr_aliases`], with stockade's
/// own values.
pub(crate) fn scrub_inherited_identity() {
    for key in IDENTITY_KEYS {
        std::env::remove_var(key);
    }
}

/// Upstream names added by [`add_herdr_aliases`].
pub(crate) fn alias_keys() -> impl Iterator<Item = &'static str> {
    ALIASES.iter().map(|(_, upstream)| *upstream)
}

pub(crate) fn is_alias_key(key: &str) -> bool {
    alias_keys().any(|alias| alias == key)
}

/// For every stockade identity variable in `env`, add the upstream name with the
/// same value. Existing upstream-named entries are replaced, so a plugin launch
/// cannot spoof them; variables that are not set are not invented.
pub(crate) fn add_herdr_aliases(env: &mut Vec<(String, String)>) {
    let mut aliases = Vec::new();
    for (ours, upstream) in ALIASES {
        if let Some((_, value)) = env.iter().rev().find(|(key, _)| key == ours) {
            aliases.push((upstream.to_string(), value.clone()));
        }
    }
    env.retain(|(key, _)| !is_alias_key(key));
    env.extend(aliases);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(key: &str, value: &str) -> (String, String) {
        (key.to_string(), value.to_string())
    }

    #[test]
    fn mirrors_each_present_variable_under_the_upstream_name() {
        let mut env = vec![
            pair("STOCKADE_ENV", "1"),
            pair("STOCKADE_PANE_ID", "w1:p1"),
            pair("HERDR_PLUGIN_ID", "example"),
        ];
        add_herdr_aliases(&mut env);

        assert!(env.contains(&pair("HERDR_ENV", "1")));
        assert!(env.contains(&pair("HERDR_PANE_ID", "w1:p1")));
        assert!(env.contains(&pair("STOCKADE_PANE_ID", "w1:p1")));
        assert!(env.contains(&pair("HERDR_PLUGIN_ID", "example")));
    }

    #[test]
    fn does_not_invent_variables_that_are_not_set() {
        let mut env = vec![pair("STOCKADE_ENV", "1")];
        add_herdr_aliases(&mut env);

        let keys: Vec<_> = env.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["STOCKADE_ENV", "HERDR_ENV"]);
    }

    #[test]
    fn replaces_upstream_named_entries_instead_of_trusting_them() {
        let mut env = vec![
            pair("HERDR_SOCKET_PATH", "/spoofed.sock"),
            pair("HERDR_TAB_ID", "spoofed"),
            pair("STOCKADE_SOCKET_PATH", "/real.sock"),
        ];
        add_herdr_aliases(&mut env);

        assert_eq!(
            env.iter()
                .filter(|(key, _)| key == "HERDR_SOCKET_PATH")
                .collect::<Vec<_>>(),
            [&pair("HERDR_SOCKET_PATH", "/real.sock")]
        );
        assert!(!env.iter().any(|(key, _)| key == "HERDR_TAB_ID"));
    }

    #[test]
    fn scrub_removes_the_whole_identity_family_and_nothing_else() {
        for key in IDENTITY_KEYS {
            std::env::set_var(key, "foreign");
        }
        std::env::set_var("HERDR_LOG", "keep");
        std::env::set_var("HERDR_PLUGIN_ID", "keep");

        scrub_inherited_identity();

        for key in IDENTITY_KEYS {
            assert!(std::env::var_os(key).is_none(), "{key} survived the scrub");
        }
        assert_eq!(std::env::var("HERDR_LOG").as_deref(), Ok("keep"));
        assert_eq!(std::env::var("HERDR_PLUGIN_ID").as_deref(), Ok("keep"));
    }

    #[test]
    fn identity_keys_include_every_alias() {
        for alias in alias_keys() {
            assert!(IDENTITY_KEYS.contains(&alias), "{alias} is not scrubbed");
        }
    }

    #[test]
    fn is_idempotent() {
        let mut env = vec![pair("STOCKADE_ENV", "1"), pair("STOCKADE_TAB_ID", "w1:t1")];
        add_herdr_aliases(&mut env);
        let once = env.clone();
        add_herdr_aliases(&mut env);
        assert_eq!(env.len(), once.len());
    }

    #[test]
    fn alias_keys_cover_exactly_the_renamed_family_minus_session() {
        let keys: Vec<_> = alias_keys().collect();
        assert_eq!(keys.len(), 6);
        assert!(keys.iter().all(|key| key.starts_with("HERDR_")));
        assert!(is_alias_key("HERDR_BIN_PATH"));
        assert!(!is_alias_key("HERDR_PLUGIN_ID"));
    }
}
