//! The reasoning controls of a model, the wish of a caller and the setting that
//! follows from both (MEDULLA-DECISION-ENGINE-R815.1, R039.4).
//!
//! [`ReasoningControls`] says what a model takes, [`ReasoningWish`] what a
//! caller wants, and [`choose_setting`] is the one function that turns them
//! into the one value the model is called with.

use serde::{Deserialize, Serialize};

/// Most values one model lists.
pub const MAX_REASONING_VALUES: usize = 16;
/// Most strengths one model lists.
pub const MAX_STRENGTHS: usize = 16;
/// Longest value, default or strength, in bytes.
pub const MAX_REASONING_TEXT_BYTES: usize = 64;
/// The value that switches reasoning off, for every form of control.
pub const REASONING_OFF: &str = "off";
/// The one value besides `off` of a model that only switches.
pub const REASONING_ON: &str = "on";

/// Refusal code: the controls of a profile contradict themselves.
pub const REASONING_CONTROLS_INVALID: &str = "REASONING_CONTROLS_INVALID";
/// Refusal code: the model does not have the value that was asked for.
pub const REASONING_VALUE_UNKNOWN: &str = "REASONING_VALUE_UNKNOWN";
/// Refusal code: the policy forbids the value that was asked for.
pub const REASONING_VALUE_FORBIDDEN: &str = "REASONING_VALUE_FORBIDDEN";

/// How a model takes its reasoning setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ReasoningForm {
    /// The model has no control.
    None,
    /// Reasoning is on or off.
    OnOff,
    /// Named levels.
    NamedLevels,
    /// A budget of tokens, given as a few steps.
    TokenBudget,
}

impl ReasoningForm {
    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OnOff => "on_off",
            Self::NamedLevels => "named_levels",
            Self::TokenBudget => "token_budget",
        }
    }
}

/// The reasoning controls a model profile states. A profile without this part
/// means that the controls are not known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReasoningControls {
    /// The form of the control.
    pub form: ReasoningForm,
    /// The values the model takes, from the least to the most, without `off`.
    /// `on_off` lists `on`; `token_budget` lists whole numbers of tokens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    /// Whether reasoning can be switched off; the value for it is `off`.
    #[serde(default)]
    pub can_switch_off: bool,
    /// The value the model uses when none is sent; absent only for the form `none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    /// What the model is good at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strengths: Vec<String>,
}

/// Whether `text` can be a value of a control: short, without spaces around it.
pub fn is_reasoning_value(text: &str) -> bool {
    plain(text)
}

fn plain(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_REASONING_TEXT_BYTES
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

fn distinct(texts: &[String]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    texts.iter().all(|text| seen.insert(text.as_str()))
}

impl ReasoningControls {
    /// Whether the controls fit together; otherwise the refusal with its code.
    pub fn validate(&self) -> Result<(), String> {
        let invalid = |detail: &str| Err(format!("{REASONING_CONTROLS_INVALID}: {detail}"));
        if self.allowed_values().len() > MAX_REASONING_VALUES {
            return invalid("a model lists at most 16 values, off included");
        }
        if !self.values.iter().all(|value| plain(value)) || !distinct(&self.values) {
            return invalid(
                "each value is a short text without spaces around it and is listed once",
            );
        }
        if self.values.iter().any(|value| value == REASONING_OFF) {
            return invalid("off is stated by can_switch_off and not listed");
        }
        if self.strengths.len() > MAX_STRENGTHS
            || !self.strengths.iter().all(|strength| plain(strength))
            || !distinct(&self.strengths)
        {
            return invalid("at most 16 strengths, each a short text that is listed once");
        }
        match self.form {
            ReasoningForm::None => {
                if !self.values.is_empty() || self.can_switch_off || self.default_value.is_some() {
                    return invalid(
                        "a model without a control has no value, no off and no default",
                    );
                }
                return Ok(());
            }
            ReasoningForm::OnOff => {
                if self.values != [REASONING_ON] || !self.can_switch_off {
                    return invalid("on_off lists the value on and can be switched off");
                }
            }
            ReasoningForm::NamedLevels => {
                if self.values.is_empty() {
                    return invalid("named_levels lists its levels");
                }
            }
            ReasoningForm::TokenBudget => {
                let steps: Option<Vec<u32>> = self
                    .values
                    .iter()
                    // The one spelling of a number, so that equal budgets are equal texts.
                    .map(|v| {
                        v.parse::<u32>()
                            .ok()
                            .filter(|n| *n > 0 && n.to_string() == **v)
                    })
                    .collect();
                match steps {
                    Some(steps) if !steps.is_empty() && steps.windows(2).all(|w| w[0] < w[1]) => {}
                    _ => return invalid("token_budget lists rising whole numbers of tokens"),
                }
            }
        }
        match &self.default_value {
            Some(default) if self.position(default).is_some() => Ok(()),
            _ => invalid("the default is one of the values of the model"),
        }
    }

    /// Every value the model takes, from the least to the most, `off` first.
    pub fn allowed_values(&self) -> Vec<String> {
        self.can_switch_off
            .then(|| REASONING_OFF.to_string())
            .into_iter()
            .chain(self.values.iter().cloned())
            .collect()
    }

    fn position(&self, value: &str) -> Option<usize> {
        self.allowed_values().iter().position(|v| v == value)
    }
}

/// What a caller wants of the reasoning of a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ReasoningWish {
    /// No reasoning.
    Off,
    /// The least reasoning that is not off.
    Least,
    /// The most reasoning.
    Most,
    /// The engine chooses.
    Free,
    /// Exactly this value.
    Exact {
        /// A value of the model.
        value: String,
    },
}

impl ReasoningWish {
    /// The wish without its value.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Least => "least",
            Self::Most => "most",
            Self::Free => "free",
            Self::Exact { .. } => "exact",
        }
    }

    /// Whether the wish is well formed.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Exact { value } if !plain(value) => Err(format!(
                "{REASONING_VALUE_UNKNOWN}: an exact wish names its value as a short text"
            )),
            _ => Ok(()),
        }
    }
}

/// The wish of one step and the model it is for. The model is the claim of the
/// host that runs the step; naming it selects nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepReasoning {
    /// The wish.
    pub wish: ReasoningWish,
    /// The profile of the model that runs the step; absent when the host does not name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_profile: Option<String>,
}

/// Why the setting is what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SettingReason {
    /// The value is the one the wish names.
    AsWished,
    /// The engine chose the default of the model.
    ModelDefault,
    /// The policy allows less than the wish; the value is the most it allows.
    LoweredByPolicy,
    /// The model has no control, so no value is sent.
    NoControl,
    /// The controls of the model are not known, so it runs with its default.
    ControlsUnknown,
}

impl SettingReason {
    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AsWished => "as_wished",
            Self::ModelDefault => "model_default",
            Self::LoweredByPolicy => "lowered_by_policy",
            Self::NoControl => "no_control",
            Self::ControlsUnknown => "controls_unknown",
        }
    }
}

/// The one setting a model is called with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReasoningSetting {
    /// The wish it follows from; absent when the caller stated none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wish: Option<ReasoningWish>,
    /// The value to send; absent means that none is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Why it is this value.
    pub reason: SettingReason,
}

/// Turn a wish into the value of one model. `most_allowed` is how many values
/// the policy allows, counted from the least one and with `off` as the first;
/// `None` allows all. A wish that cannot be met is refused by its code with the
/// allowed values; a loose wish goes to the next allowed value and the reason
/// says so.
pub fn choose_setting(
    controls: Option<&ReasoningControls>,
    wish: Option<&ReasoningWish>,
    most_allowed: Option<usize>,
) -> Result<ReasoningSetting, String> {
    let setting = |value: Option<&String>, reason| {
        Ok(ReasoningSetting {
            wish: wish.cloned(),
            value: value.cloned(),
            reason,
        })
    };
    if let Some(wish) = wish {
        wish.validate()?;
    }
    let Some(controls) = controls else {
        return match wish {
            Some(ReasoningWish::Exact { value }) => Err(format!(
                "{REASONING_VALUE_UNKNOWN}: `{value}` cannot be checked, the controls of the model \
                 are not known"
            )),
            _ => setting(None, SettingReason::ControlsUnknown),
        };
    };
    let values = controls.allowed_values();
    // A policy that allows nothing still leaves the least value of the model.
    let permitted = &values[..most_allowed
        .unwrap_or(values.len())
        .clamp(values.len().min(1), values.len())];
    let named = |value: &str| -> Result<ReasoningSetting, String> {
        if permitted.iter().any(|v| v == value) {
            return setting(Some(&value.to_string()), SettingReason::AsWished);
        }
        let code = if values.iter().any(|v| v == value) {
            REASONING_VALUE_FORBIDDEN
        } else {
            REASONING_VALUE_UNKNOWN
        };
        Err(format!(
            "{code}: `{value}` is not allowed; the allowed values are [{}]",
            permitted.join(", ")
        ))
    };
    match wish {
        Some(ReasoningWish::Exact { value }) => named(value),
        Some(ReasoningWish::Off) => named(REASONING_OFF),
        _ if controls.form == ReasoningForm::None => setting(None, SettingReason::NoControl),
        Some(ReasoningWish::Least) => {
            // The least value that is not off; where the policy allows only
            // off, that is the next one.
            match permitted.iter().find(|value| *value != REASONING_OFF) {
                Some(value) => setting(Some(value), SettingReason::AsWished),
                None => setting(permitted.last(), SettingReason::LoweredByPolicy),
            }
        }
        Some(ReasoningWish::Most) => setting(
            permitted.last(),
            if permitted.len() == values.len() {
                SettingReason::AsWished
            } else {
                SettingReason::LoweredByPolicy
            },
        ),
        Some(ReasoningWish::Free) | None => match &controls.default_value {
            Some(default) if permitted.contains(default) => {
                setting(Some(default), SettingReason::ModelDefault)
            }
            _ => setting(permitted.last(), SettingReason::LoweredByPolicy),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels() -> ReasoningControls {
        ReasoningControls {
            form: ReasoningForm::NamedLevels,
            values: ["low", "medium", "high"].map(String::from).to_vec(),
            can_switch_off: false,
            default_value: Some("medium".into()),
            strengths: vec!["code".into()],
        }
    }

    fn none() -> ReasoningControls {
        ReasoningControls {
            form: ReasoningForm::None,
            values: Vec::new(),
            can_switch_off: false,
            default_value: None,
            strengths: Vec::new(),
        }
    }

    fn exact(value: &str) -> ReasoningWish {
        ReasoningWish::Exact {
            value: value.into(),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R815.1
    #[test]
    fn each_form_of_control_is_accepted_and_a_contradiction_is_refused() {
        let switch = ReasoningControls {
            form: ReasoningForm::OnOff,
            values: vec!["on".into()],
            can_switch_off: true,
            default_value: Some("off".into()),
            strengths: Vec::new(),
        };
        let budget = ReasoningControls {
            form: ReasoningForm::TokenBudget,
            values: ["1024", "4096", "16384"].map(String::from).to_vec(),
            can_switch_off: true,
            default_value: Some("4096".into()),
            strengths: Vec::new(),
        };
        for good in [&none(), &switch, &levels(), &budget] {
            assert_eq!(good.validate(), Ok(()));
        }
        let mut bad = Vec::new();
        let mut change = |base: &ReasoningControls, edit: &dyn Fn(&mut ReasoningControls)| {
            let mut changed = base.clone();
            edit(&mut changed);
            bad.push(changed);
        };
        change(&none(), &|c| c.can_switch_off = true);
        change(&none(), &|c| c.default_value = Some("on".into()));
        change(&switch, &|c| c.can_switch_off = false);
        change(&switch, &|c| c.values = vec!["yes".into()]);
        change(&levels(), &|c| c.values.clear());
        change(&levels(), &|c| c.values.push("low".into()));
        change(&levels(), &|c| c.values.push(String::new()));
        change(&levels(), &|c| c.values.push("off".into()));
        change(&levels(), &|c| c.default_value = Some("off".into()));
        change(&levels(), &|c| c.default_value = None);
        change(&levels(), &|c| {
            c.values = (0..17).map(|n| format!("l{n}")).collect();
            c.default_value = Some("l0".into());
        });
        change(&levels(), &|c| c.strengths.push("code".into()));
        change(&budget, &|c| c.values = vec!["4096".into(), "1024".into()]);
        change(&budget, &|c| c.values = vec!["04096".into(), "8192".into()]);
        change(&budget, &|c| c.values = vec!["0".into(), "4096".into()]);
        for controls in bad {
            let refused = controls.validate().unwrap_err();
            assert!(
                refused.starts_with("REASONING_CONTROLS_INVALID: "),
                "{controls:?}: {refused}"
            );
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R039.4
    #[test]
    fn a_wish_gives_one_value_or_one_named_refusal() {
        let model = levels();
        let chosen = |wish: Option<ReasoningWish>, most: Option<usize>| {
            choose_setting(Some(&model), wish.as_ref(), most)
                .map(|setting| (setting.value.unwrap_or_default(), setting.reason))
        };
        use SettingReason::*;
        assert_eq!(chosen(None, None), Ok(("medium".into(), ModelDefault)));
        assert_eq!(
            chosen(Some(ReasoningWish::Free), None),
            Ok(("medium".into(), ModelDefault))
        );
        assert_eq!(
            chosen(Some(ReasoningWish::Least), None),
            Ok(("low".into(), AsWished))
        );
        assert_eq!(
            chosen(Some(ReasoningWish::Most), None),
            Ok(("high".into(), AsWished))
        );
        assert_eq!(
            chosen(Some(exact("high")), None),
            Ok(("high".into(), AsWished))
        );
        // The policy allows two values: the loose wishes go to the next one.
        assert_eq!(
            chosen(Some(ReasoningWish::Most), Some(2)),
            Ok(("medium".into(), LoweredByPolicy))
        );
        assert_eq!(chosen(None, Some(1)), Ok(("low".into(), LoweredByPolicy)));
        assert_eq!(
            chosen(Some(exact("high")), Some(2)).unwrap_err(),
            "REASONING_VALUE_FORBIDDEN: `high` is not allowed; the allowed values are [low, medium]"
        );
        assert_eq!(
            chosen(Some(exact("extreme")), None).unwrap_err(),
            "REASONING_VALUE_UNKNOWN: `extreme` is not allowed; the allowed values are \
             [low, medium, high]"
        );
        assert!(chosen(Some(ReasoningWish::Off), None)
            .unwrap_err()
            .starts_with("REASONING_VALUE_UNKNOWN: `off`"));
        assert!(chosen(Some(exact("")), None).is_err());
    }

    // spec: MEDULLA-DECISION-ENGINE-R039.4
    #[test]
    fn unknown_controls_and_no_control_send_no_value_and_say_why() {
        let unknown = choose_setting(None, Some(&ReasoningWish::Most), None).unwrap();
        assert_eq!(unknown.value, None);
        assert_eq!(unknown.reason, SettingReason::ControlsUnknown);
        assert!(choose_setting(None, Some(&exact("high")), None)
            .unwrap_err()
            .starts_with("REASONING_VALUE_UNKNOWN: "));
        let none = none();
        let without = choose_setting(Some(&none), Some(&ReasoningWish::Most), None).unwrap();
        assert_eq!(without.value, None);
        assert_eq!(without.reason, SettingReason::NoControl);
        assert!(choose_setting(Some(&none), Some(&ReasoningWish::Off), None).is_err());
    }
}
