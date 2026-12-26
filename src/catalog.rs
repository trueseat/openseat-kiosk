//! The commands the FreeKiosk app understands.

use serde_json::{Map, Value};

pub struct Command {
    pub name: &'static str,
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

const fn plain(name: &'static str) -> Command {
    with(name, &[])
}

const fn with(name: &'static str, required: &'static [&'static str]) -> Command {
    Command {
        name,
        required,
        optional: &[],
    }
}

pub const COMMANDS: &[Command] = &[
    plain("screen_on"),
    plain("screen_off"),
    plain("wake"),
    plain("reload"),
    plain("clear_cache"),
    plain("screensaver_on"),
    plain("screensaver_off"),
    plain("screenshot"),
    plain("reboot"),
    plain("audio_stop"),
    with("toast", &["message"]),
    with("speak", &["text"]),
    with("play_sound", &["url"]),
    with("launch_app", &["package_name"]),
    with("execute_js", &["code"]),
    Command {
        name: "add_wifi_network",
        required: &["ssid"],
        optional: &["password"],
    },
];

/// Checks a command's name and parameters. The error says what is wrong.
pub fn check(name: &str, params: &Map<String, Value>) -> Result<(), String> {
    let Some(command) = COMMANDS.iter().find(|c| c.name == name) else {
        let known: Vec<_> = COMMANDS.iter().map(|c| c.name).collect();
        return Err(format!(
            "unknown command \"{name}\"; known: {}",
            known.join(", ")
        ));
    };
    for key in command.required {
        if params
            .get(*key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .is_empty()
        {
            return Err(format!("{name} needs the text parameter \"{key}\""));
        }
    }
    for (key, value) in params {
        if !command.required.contains(&key.as_str()) && !command.optional.contains(&key.as_str()) {
            return Err(format!("{name} has no parameter \"{key}\""));
        }
        if !value.is_string() {
            return Err(format!("the parameter \"{key}\" must be text"));
        }
    }
    Ok(())
}
