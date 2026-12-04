use std::collections::BTreeSet;

use crossterm::event::KeyCode;
use tracing::warn;

use super::{
    keybinds::{
        format_key_combo, normalize_key_combo, parse_key_combo, terminal_key_matches_combo,
        KeyCombo,
    },
    model::CopyModeConfig,
};
use crate::input::TerminalKey;

macro_rules! copy_mode_actions {
    ($($variant:ident => $name:literal,)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum CopyModeAction {
            $($variant,)+
        }

        impl CopyModeAction {
            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

copy_mode_actions! {
    MoveLeft => "move_left",
    MoveRight => "move_right",
    MoveUp => "move_up",
    MoveDown => "move_down",
    PageUp => "page_up",
    PageDown => "page_down",
    HalfPageUp => "half_page_up",
    HalfPageDown => "half_page_down",
    LineStart => "line_start",
    LineEnd => "line_end",
    FirstNonBlank => "first_non_blank",
    HistoryStart => "history_start",
    HistoryEnd => "history_end",
    Select => "select",
    SelectLine => "select_line",
    Copy => "copy",
    Exit => "exit",
    NextWord => "next_word",
    PreviousWord => "previous_word",
    NextWordEnd => "next_word_end",
    NextBigWord => "next_big_word",
    PreviousBigWord => "previous_big_word",
    NextBigWordEnd => "next_big_word_end",
    PreviousParagraph => "previous_paragraph",
    NextParagraph => "next_paragraph",
    SearchForward => "search_forward",
    SearchBackward => "search_backward",
    RepeatSearch => "repeat_search",
    RepeatSearchReverse => "repeat_search_reverse",
    SearchNext => "search_next",
    SearchPrevious => "search_previous",
}

/// `[copy_mode.keys]` after validation.
#[derive(Debug, Clone, Default)]
pub(crate) struct CopyModeKeybinds {
    bindings: Vec<(KeyCombo, CopyModeAction)>,
    /// Actions whose built-in keys no longer apply.
    overridden: BTreeSet<CopyModeAction>,
}

impl CopyModeKeybinds {
    pub(crate) fn action_for(&self, key: &TerminalKey) -> Option<CopyModeAction> {
        self.bindings
            .iter()
            .find(|(combo, _)| terminal_key_matches_combo(key, *combo))
            .map(|(_, action)| *action)
    }

    pub(crate) fn overrides(&self, action: CopyModeAction) -> bool {
        self.overridden.contains(&action)
    }

    /// The keys to advertise for an action: its first configured key, or the
    /// built-in labels that no other action has claimed. `skip_escape` leaves
    /// out Escape while it clears instead of running the action.
    pub(crate) fn hint_keys(
        &self,
        action: CopyModeAction,
        builtin: &[&str],
        skip_escape: bool,
    ) -> Vec<String> {
        if self.overrides(action) {
            return self
                .bindings
                .iter()
                .find(|((code, _), bound)| {
                    *bound == action && !(skip_escape && *code == KeyCode::Esc)
                })
                .map(|(combo, _)| format_key_combo(*combo))
                .into_iter()
                .collect();
        }
        builtin
            .iter()
            .filter(|label| {
                // Match the way dispatch does, so `shift+g` also claims `G`.
                parse_key_combo(label).is_some_and(|(code, modifiers)| {
                    self.action_for(&TerminalKey::new(code, modifiers))
                        .is_none()
                })
            })
            .map(|label| (*label).to_owned())
            .collect()
    }
}

impl CopyModeConfig {
    /// Validate the configured keys. An action keeps its built-in keys unless it
    /// ends up with a usable key or is explicitly unbound with `""` or `[]`.
    pub(crate) fn resolve(&self) -> (CopyModeKeybinds, Vec<String>) {
        let mut keybinds = CopyModeKeybinds::default();
        let mut diagnostics = Vec::new();
        let mut report = |diagnostic: String| {
            warn!(message = %diagnostic, "config diagnostic");
            diagnostics.push(diagnostic);
        };

        for (name, config) in &self.keys {
            let field = format!("copy_mode.keys.{name}");
            let Some(action) = CopyModeAction::from_name(name) else {
                report(format!("unknown copy mode action: {field}; ignoring"));
                continue;
            };

            let mut requested_unbind = true;
            for raw in config.values() {
                let raw = raw.trim();
                if raw.is_empty() {
                    continue;
                }
                requested_unbind = false;
                let Some(combo) = parse_key_combo(raw).map(normalize_key_combo) else {
                    report(format!(
                        "invalid keybinding: {field} = {raw:?}; disabling binding"
                    ));
                    continue;
                };
                match keybinds.bindings.iter().find(|(used, _)| *used == combo) {
                    Some((_, first)) if *first != action => report(format!(
                        "duplicate keybinding: {}: kept copy_mode.keys.{}, disabled {field}",
                        format_key_combo(combo),
                        first.name(),
                    )),
                    Some(_) => {}
                    None => {
                        keybinds.bindings.push((combo, action));
                        keybinds.overridden.insert(action);
                    }
                }
            }

            if requested_unbind {
                if action == CopyModeAction::Exit {
                    report(format!("{field} cannot be unbound; keeping built-in keys"));
                } else {
                    keybinds.overridden.insert(action);
                }
            }
        }

        (keybinds, diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;
    use crate::config::Config;

    fn resolve(toml: &str) -> (CopyModeKeybinds, Vec<String>) {
        let config: Config = toml::from_str(toml).expect("config");
        config.copy_mode.resolve()
    }

    fn action(keybinds: &CopyModeKeybinds, ch: char) -> Option<CopyModeAction> {
        keybinds.action_for(&TerminalKey::new(KeyCode::Char(ch), KeyModifiers::empty()))
    }

    #[test]
    fn unusable_entries_are_reported_and_keep_builtin_keys() {
        let (keybinds, diagnostics) = resolve(
            r#"
[copy_mode.keys]
copy = "prefix+y"
exit = ""
move_lfet = "a"
select = "ctrl+"
"#,
        );

        assert_eq!(diagnostics.len(), 4, "{diagnostics:?}");
        for expected in ["copy_mode.keys.copy", "exit", "move_lfet", "select"] {
            assert!(diagnostics.iter().any(|line| line.contains(expected)));
        }
        for kept in [
            CopyModeAction::Copy,
            CopyModeAction::Exit,
            CopyModeAction::Select,
        ] {
            assert!(!keybinds.overrides(kept));
        }
        assert_eq!(action(&keybinds, 'a'), None);
    }

    #[test]
    fn global_copy_mode_binding_stays_a_keybinding_diagnostic() {
        assert!(crate::config::is_keybinding_config_diagnostic(
            "invalid keybinding: keys.copy_mode = \"ctrl+\"; disabling binding"
        ));
    }

    #[test]
    fn hints_drop_builtin_keys_claimed_by_another_spelling() {
        let (keybinds, _) = resolve("[copy_mode.keys]\nexit = \"shift+g\"\n");

        assert!(keybinds
            .hint_keys(CopyModeAction::HistoryEnd, &["G"], false)
            .is_empty());
    }

    #[test]
    fn duplicate_keys_keep_the_first_action() {
        let (keybinds, diagnostics) = resolve(
            r#"
[copy_mode.keys]
copy = "a"
exit = "a"
"#,
        );

        assert_eq!(action(&keybinds, 'a'), Some(CopyModeAction::Copy));
        assert!(!keybinds.overrides(CopyModeAction::Exit));
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(!crate::config::is_keybinding_config_diagnostic(
            &diagnostics[0]
        ));
    }

    #[test]
    fn empty_values_unbind_builtin_keys() {
        let (keybinds, diagnostics) = resolve(
            r#"
[copy_mode.keys]
move_left = ""
move_right = []
"#,
        );

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(keybinds.overrides(CopyModeAction::MoveLeft));
        assert!(keybinds.overrides(CopyModeAction::MoveRight));
    }
}
