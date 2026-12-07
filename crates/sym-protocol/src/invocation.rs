//! A validated call of one manifest command.
//!
//! The daemon never dispatches on a raw string map: an [`Invocation`] can only be
//! built against [`crate::manifest::COMMANDS`], so an unknown command name, an
//! unknown argument or a value outside an enum is rejected before anything
//! touches the workspace.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::manifest::{ArgKind, ArgSpec, CommandSpec, find};

/// One command with its arguments, already checked against the manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invocation {
    command: String,
    #[serde(default)]
    args: BTreeMap<String, String>,
}

/// Why an invocation could not be built.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvocationError {
    /// No command of that name exists in the manifest.
    #[error("unknown command `{0}`; run `sym commands` for the list")]
    UnknownCommand(String),
    /// The command has no such argument.
    #[error("`{command}` takes no argument named `{arg}`")]
    UnknownArg {
        /// Command name.
        command: String,
        /// Offending argument.
        arg: String,
    },
    /// A required argument was not supplied.
    #[error("`{command}` requires `{arg}`: {summary}")]
    MissingArg {
        /// Command name.
        command: String,
        /// Missing argument.
        arg: String,
        /// The argument's one-line description.
        summary: &'static str,
    },
    /// A numeric argument was not a number.
    #[error("`{command}` argument `{arg}` must be a number, got `{value}`")]
    NotANumber {
        /// Command name.
        command: String,
        /// Offending argument.
        arg: String,
        /// The value that was supplied.
        value: String,
    },
    /// An enum argument was outside its allowed values.
    #[error("`{command}` argument `{arg}` must be one of {}; got `{value}`", allowed.join(", "))]
    NotInEnum {
        /// Command name.
        command: String,
        /// Offending argument.
        arg: String,
        /// The value that was supplied.
        value: String,
        /// The values that would have been accepted.
        allowed: &'static [&'static str],
    },
}

impl Invocation {
    /// Build an invocation, filling in defaults and validating every value.
    pub fn new(
        command: &str,
        args: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, InvocationError> {
        let spec = find(command).ok_or_else(|| InvocationError::UnknownCommand(command.into()))?;
        let mut supplied: BTreeMap<String, String> = BTreeMap::new();
        for (key, value) in args {
            if !spec.args.iter().any(|arg| arg.name == key) {
                return Err(InvocationError::UnknownArg {
                    command: spec.name.into(),
                    arg: key,
                });
            }
            supplied.insert(key, value);
        }
        for arg in spec.args {
            match supplied.get(arg.name) {
                Some(value) => validate_value(spec, arg, value)?,
                None => match arg.default {
                    Some(default) => {
                        validate_value(spec, arg, default)?;
                        supplied.insert(arg.name.to_string(), default.to_string());
                    }
                    None => {
                        return Err(InvocationError::MissingArg {
                            command: spec.name.into(),
                            arg: arg.name.into(),
                            summary: arg.summary,
                        });
                    }
                },
            }
        }
        Ok(Self {
            command: spec.name.to_string(),
            args: supplied,
        })
    }

    /// An invocation of a command that takes no arguments.
    pub fn bare(command: &str) -> Result<Self, InvocationError> {
        Self::new(command, std::iter::empty())
    }

    /// Command name.
    pub fn command(&self) -> &str {
        &self.command
    }

    /// The manifest entry for this command.
    ///
    /// # Panics
    ///
    /// Only when the manifest changed underneath a stored invocation, which unit
    /// tests catch; dispatch never sees a panic in practice.
    pub fn spec(&self) -> &'static CommandSpec {
        find(&self.command).expect("invocation was built from the manifest")
    }

    /// Every argument, defaults included.
    pub fn args(&self) -> &BTreeMap<String, String> {
        &self.args
    }

    /// Raw argument value, if present.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.args.get(name).map(String::as_str)
    }

    /// Argument value, or the empty string when absent or empty.
    pub fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or("")
    }

    /// Argument value parsed as a signed integer.
    ///
    /// # Panics
    ///
    /// Never for an invocation built with [`Invocation::new`], which validates
    /// numeric arguments; a hand-built invocation from JSON is validated again by
    /// [`Invocation::validate`] before dispatch.
    pub fn number(&self, name: &str) -> i64 {
        self.get(name)
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    }

    /// Whether an argument was supplied at all.
    pub fn has(&self, name: &str) -> bool {
        self.args.contains_key(name)
    }

    /// Re-validate a deserialized invocation, since JSON can bypass the constructor.
    pub fn validate(&self) -> Result<(), InvocationError> {
        let rebuilt = Invocation::new(
            &self.command,
            self.args
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        )?;
        if rebuilt.args == self.args {
            return Ok(());
        }
        // Defaults were missing in the wire form; accept the rebuilt value.
        Err(InvocationError::MissingArg {
            command: self.command.clone(),
            arg: rebuilt
                .args
                .keys()
                .find(|key| !self.args.contains_key(*key))
                .cloned()
                .unwrap_or_default(),
            summary: "argument required by the manifest",
        })
    }

    /// Re-validate and return the version with defaults filled in.
    pub fn normalized(&self) -> Result<Self, InvocationError> {
        Invocation::new(
            &self.command,
            self.args
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        )
    }
}

fn validate_value(
    spec: &'static CommandSpec,
    arg: &ArgSpec,
    value: &str,
) -> Result<(), InvocationError> {
    match arg.kind {
        ArgKind::Text | ArgKind::Id => Ok(()),
        ArgKind::Number => {
            value
                .parse::<i64>()
                .map(|_| ())
                .map_err(|_| InvocationError::NotANumber {
                    command: spec.name.into(),
                    arg: arg.name.into(),
                    value: value.into(),
                })
        }
        ArgKind::Float => value
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|_| ())
            .ok_or_else(|| InvocationError::NotANumber {
                command: spec.name.into(),
                arg: arg.name.into(),
                value: value.into(),
            }),
        ArgKind::Enum(allowed) => {
            if allowed.contains(&value) {
                Ok(())
            } else {
                Err(InvocationError::NotInEnum {
                    command: spec.name.into(),
                    arg: arg.name.into(),
                    value: value.into(),
                    allowed,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn fills_in_declared_defaults() {
        let invocation = Invocation::new("pane.dump", args(&[("pane", "pane-1")])).expect("valid");
        assert_eq!(invocation.text("format"), "text");
        assert_eq!(invocation.text("pane"), "pane-1");
    }

    #[test]
    fn rejects_unknown_command() {
        let err = Invocation::new("pane.teleport", args(&[])).expect_err("must fail");
        assert!(matches!(err, InvocationError::UnknownCommand(_)));
        assert!(err.to_string().contains("sym commands"));
    }

    #[test]
    fn rejects_unknown_argument() {
        let err = Invocation::new("pane.focus", args(&[("pane", "p1"), ("colour", "red")]))
            .expect_err("must fail");
        assert_eq!(
            err,
            InvocationError::UnknownArg {
                command: "pane.focus".into(),
                arg: "colour".into()
            }
        );
    }

    #[test]
    fn rejects_missing_required_argument() {
        let err = Invocation::new("pane.split", args(&[("pane", "p1")])).expect_err("must fail");
        match err {
            InvocationError::MissingArg {
                command,
                arg,
                summary,
            } => {
                assert_eq!(command, "pane.split");
                assert_eq!(arg, "dir");
                assert!(!summary.is_empty());
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn rejects_value_outside_enum() {
        let err = Invocation::new("pane.split", args(&[("pane", "p1"), ("dir", "sideways")]))
            .expect_err("must fail");
        match err {
            InvocationError::NotInEnum { allowed, value, .. } => {
                assert_eq!(allowed, &["left", "right", "up", "down"]);
                assert_eq!(value, "sideways");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn theme_font_accepts_decimal_and_integer_sizes_and_rejects_nan() {
        assert!(
            Invocation::new(
                "theme.font",
                args(&[("family", "SF Mono"), ("size", "13.0")])
            )
            .is_ok()
        );
        assert!(
            Invocation::new(
                "theme.font",
                args(&[("family", "SF Mono"), ("size", "12.5")])
            )
            .is_ok()
        );
        assert!(matches!(
            Invocation::new(
                "theme.font",
                args(&[("family", "SF Mono"), ("size", "NaN")])
            ),
            Err(InvocationError::NotANumber { .. })
        ));
    }

    #[test]
    fn rejects_non_numeric_where_a_number_is_required() {
        let err = Invocation::new(
            "pane.resize",
            args(&[("pane", "p1"), ("cols", "eighty"), ("rows", "24")]),
        )
        .expect_err("must fail");
        assert!(matches!(err, InvocationError::NotANumber { .. }));
    }

    #[test]
    fn accepts_negative_numbers_where_the_command_allows_them() {
        let invocation = Invocation::new("pane.scroll", args(&[("pane", "p1"), ("lines", "-5")]))
            .expect("valid");
        assert_eq!(invocation.number("lines"), -5);
    }

    #[test]
    fn serialized_invocation_validates_after_a_json_round_trip() {
        let invocation = Invocation::new("space.new", args(&[("name", "backend")])).expect("valid");
        let json = serde_json::to_string(&invocation).expect("serialize");
        let back: Invocation = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, invocation);
        assert_eq!(back.normalized().expect("normalizes"), invocation);
    }

    #[test]
    fn hand_built_json_without_defaults_is_rejected_until_normalized() {
        let json = r#"{"command":"space.new","args":{"name":"backend"}}"#;
        let raw: Invocation = serde_json::from_str(json).expect("deserialize");
        assert!(!raw.has("shell"), "wire form lacks the default");
        assert!(raw.validate().is_err(), "must not pass validation as-is");
        let normalized = raw.normalized().expect("defaults fill in");
        assert_eq!(normalized.text("shell"), "true");
        assert!(normalized.validate().is_ok());
    }

    #[test]
    fn json_with_a_bad_enum_value_fails_validation() {
        let json = r#"{"command":"space.new","args":{"name":"backend","shell":"maybe"}}"#;
        let raw: Invocation = serde_json::from_str(json).expect("deserialize");
        assert!(matches!(
            raw.validate(),
            Err(InvocationError::NotInEnum { .. })
        ));
    }

    #[test]
    fn bare_builds_commands_with_no_arguments() {
        assert!(Invocation::bare("commands").is_ok());
        assert!(Invocation::bare("pane.split").is_err());
    }

    #[test]
    fn spec_returns_the_manifest_entry() {
        let invocation = Invocation::bare("session.snapshot").expect("valid");
        assert_eq!(invocation.spec().category, "workspace");
        assert!(!invocation.spec().mutates);
    }
}
