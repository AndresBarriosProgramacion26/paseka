//! The C2 hive tools: their schemas, the check of their arguments, the argv of the hive's CLI
//! each call becomes, and the C2 output each CLI answer maps to (ADR-0071 sections 4 and 5; the
//! read-only snapshot tools `hive_inspect`, `hive_health` and `hive_file` of ADR-0086; the
//! reminder verbs of `hive_reminder`, ADR-0101; `hive_cooldown_clear`, ADR-0071 amendment; the
//! registration of a detached owner turn `hive_register_turn`, the notice that it ended
//! `hive_turn_ended` and the judge of `hive_accept_review`, ADR-0140 section 4; a head's question to the owner `hive_ask` and the owner's answer back to it
//! `hive_answer`, ADR-0140 section 11).

mod answer;
mod argv;
mod check;
mod schema;
#[cfg(test)]
mod tests;

use paseka_contracts::generated::c2::{
    CardRef, Empty, HiveAcceptReviewInput, HiveAnswerInput, HiveAskInput, HiveCancelInput,
    HiveCooldownClearInput, HiveCreateInput, HiveFileInput, HiveListInput, HiveRegisterTurnInput,
    HiveReminderInput, HiveResolveInput, HiveSteerInput, HiveTurnEndedInput,
};
use serde_json::{Map, Value};

pub use self::answer::answer;
pub use self::argv::argv;
pub use self::check::{
    MAX_DURATION_SECS, MAX_RECHECKS, MAX_RUNS, duration_secs, is_card_id, is_cooldown_name,
    is_cron, is_label, is_turn_id, is_via_name, is_zone, rfc3339_secs,
};
use self::check::{
    accept_review, ask_owner, cancel, cooldown_clear, create, file, inspect, list, owner_answer,
    register_turn, reminder, resolve, show, steer, turn_ended,
};
pub use self::schema::{input_schemas, list_tools};
use crate::config::Settings;

/// The tool names in the order `tools/list` serves them.
pub const NAMES: [&str; 16] = [
    "hive_create",
    "hive_list",
    "hive_show",
    "hive_steer",
    "hive_cancel",
    "hive_resolve",
    "hive_reminder",
    "hive_cooldown_clear",
    "hive_inspect",
    "hive_health",
    "hive_file",
    "hive_register_turn",
    "hive_turn_ended",
    "hive_accept_review",
    "hive_ask",
    "hive_answer",
];

/// The most bytes `hive_file` reads in one call, as the hive's `inspect.FILE_CHARS`.
pub const MAX_FILE_BYTES: u64 = 262_144;

/// The most characters of `hive_inspect`'s `waiting_on`.
pub const MAX_WAITING_CHARS: usize = 500;

/// Cards `hive_list` answers when the call gives no `limit`.
pub const DEFAULT_LIST_LIMIT: usize = 20;

/// The most characters of a line taken from the CLI's answer.
pub const MAX_LINE_CHARS: usize = 500;

/// The most characters of a title in an answer.
pub const MAX_TITLE_CHARS: usize = 200;

/// The most characters of the CLI's stderr line in an error.
pub const MAX_ERROR_CHARS: usize = 300;

/// The most characters of a vendor or executor name of `hive_cooldown_clear`.
pub const MAX_COOLDOWN_NAME_CHARS: usize = 64;

/// The most bytes of UTF-8 of a reminder text, as the hive's `REMINDER_MAX_BYTES`.
pub const MAX_REMINDER_BYTES: usize = 32_768;

/// The arguments decoded into their generated C2 type.
macro_rules! typed {
    ($name:expr, $args:expr) => {
        serde_json::from_value($args)
            .map_err(|e| Refusal(format!("{}: invalid arguments: {e}", $name)))
    };
}

/// One checked call.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    /// `hive_create`.
    Create(Box<HiveCreateInput>),
    /// `hive_list`.
    List(HiveListInput),
    /// `hive_show`.
    Show(CardRef),
    /// `hive_steer`.
    Steer(HiveSteerInput),
    /// `hive_cancel`.
    Cancel(HiveCancelInput),
    /// `hive_resolve`.
    Resolve(HiveResolveInput),
    /// `hive_reminder`.
    Reminder(HiveReminderInput),
    /// `hive_cooldown_clear`.
    CooldownClear(HiveCooldownClearInput),
    /// `hive_inspect`.
    Inspect(CardRef),
    /// `hive_health`.
    Health,
    /// `hive_file`.
    File(HiveFileInput),
    /// `hive_register_turn`.
    RegisterTurn(HiveRegisterTurnInput),
    /// `hive_turn_ended`.
    TurnEnded(HiveTurnEndedInput),
    /// `hive_accept_review`.
    AcceptReview(HiveAcceptReviewInput),
    /// `hive_ask`.
    Ask(HiveAskInput),
    /// `hive_answer`.
    Answer(HiveAnswerInput),
}

impl Call {
    /// The tool's name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Create(_) => "hive_create",
            Self::List(_) => "hive_list",
            Self::Show(_) => "hive_show",
            Self::Steer(_) => "hive_steer",
            Self::Cancel(_) => "hive_cancel",
            Self::Resolve(_) => "hive_resolve",
            Self::Reminder(_) => "hive_reminder",
            Self::CooldownClear(_) => "hive_cooldown_clear",
            Self::Inspect(_) => "hive_inspect",
            Self::Health => "hive_health",
            Self::File(_) => "hive_file",
            Self::RegisterTurn(_) => "hive_register_turn",
            Self::TurnEnded(_) => "hive_turn_ended",
            Self::AcceptReview(_) => "hive_accept_review",
            Self::Ask(_) => "hive_ask",
            Self::Answer(_) => "hive_answer",
        }
    }

    /// The card the call names, if any.
    pub fn card(&self) -> Option<&str> {
        match self {
            Self::Show(c) | Self::Inspect(c) => Some(&c.card_id),
            Self::Steer(c) => Some(&c.card_id),
            Self::Cancel(c) => Some(&c.card_id),
            Self::Resolve(c) => Some(&c.card_id),
            Self::Reminder(c) => Some(&c.card_id),
            Self::File(c) => Some(&c.card_id),
            Self::AcceptReview(c) => Some(&c.card_id),
            Self::Ask(c) => Some(&c.card_id),
            Self::Answer(c) => Some(&c.card_id),
            Self::Create(_)
            | Self::List(_)
            | Self::Health
            | Self::CooldownClear(_)
            | Self::RegisterTurn(_)
            | Self::TurnEnded(_) => None,
        }
    }
}

/// Why a call's arguments are refused or its run failed: the text the model sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn refuse<T>(text: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal(text.into()))
}

/// The call of tool `name` with `arguments`; `None` for a tool this server does not have.
///
/// # Errors
/// [`Refusal`] naming the first rule the arguments break.
pub fn parse(name: &str, arguments: &Value) -> Option<Result<Call, Refusal>> {
    let args = match arguments {
        Value::Null => Value::Object(Map::new()),
        other => other.clone(),
    };
    let decode = |what| -> Result<_, Refusal> {
        if !args.is_object() {
            return refuse(format!("{what}: the arguments must be an object"));
        }
        Ok(args.clone())
    };
    let call = match name {
        "hive_create" => decode(name).and_then(|a| typed!(name, a).and_then(create)),
        "hive_list" => decode(name).and_then(|a| typed!(name, a).and_then(list)),
        "hive_show" => decode(name).and_then(|a| typed!(name, a).and_then(show)),
        "hive_steer" => decode(name).and_then(|a| typed!(name, a).and_then(steer)),
        "hive_cancel" => decode(name).and_then(|a| typed!(name, a).and_then(cancel)),
        "hive_resolve" => decode(name).and_then(|a| typed!(name, a).and_then(resolve)),
        "hive_reminder" => decode(name).and_then(|a| typed!(name, a).and_then(reminder)),
        "hive_cooldown_clear" => {
            decode(name).and_then(|a| typed!(name, a).and_then(cooldown_clear))
        }
        "hive_inspect" => decode(name).and_then(|a| typed!(name, a).and_then(inspect)),
        "hive_health" => decode(name).and_then(|a| typed!(name, a).map(|_: Empty| Call::Health)),
        "hive_file" => decode(name).and_then(|a| typed!(name, a).and_then(file)),
        "hive_register_turn" => decode(name).and_then(|a| typed!(name, a).and_then(register_turn)),
        "hive_turn_ended" => decode(name).and_then(|a| typed!(name, a).and_then(turn_ended)),
        "hive_accept_review" => decode(name).and_then(|a| typed!(name, a).and_then(accept_review)),
        "hive_ask" => decode(name).and_then(|a| typed!(name, a).and_then(ask_owner)),
        "hive_answer" => decode(name).and_then(|a| typed!(name, a).and_then(owner_answer)),
        _ => return None,
    };
    Some(call)
}

/// The checks of a parsed call that depend on the server's config: with `hive_mcp.hold` every
/// card waits for the owner's `hive.py release`, which a timed card cannot (ADR-0082).
///
/// # Errors
/// [`Refusal`] of a timed create while `hive_mcp.hold` is on.
pub fn admit(call: &Call, settings: &Settings) -> Result<(), Refusal> {
    if let Call::Create(c) = call
        && settings.hold
        && (c.not_before.is_some() || c.every.is_some() || c.cron.is_some())
    {
        return refuse(
            "this hive holds every card until the owner releases it (hive_mcp.hold), so a timed card cannot be made: leave out not_before, every and cron, or ask the owner",
        );
    }
    Ok(())
}
