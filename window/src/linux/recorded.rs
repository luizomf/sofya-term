//! Whether somebody takes the screen or listens to a microphone, by what `PipeWire` carries: on Wayland each recording and
//! each call goes through it. It's asked by the program that comes with it, and with neither there's nothing to tell.

use std::process::{Command, Stdio};

use serde_json::Value;

/// What the desktop gives to a program that records the screen, or shares it.
const SCREEN: &str = "Stream/Output/Video";
/// What a program takes from a microphone, or from whatever stands for one.
const MICROPHONE: &str = "Stream/Input/Audio";

/// Whether a program takes the screen, and whether one listens to a microphone.
pub fn recorded() -> [bool; 2] {
    let mut dump = Command::new("timeout");
    dump.args(["5", "pw-dump", "--no-colors"]).stdin(Stdio::null()).stderr(Stdio::null());
    let all = dump.output().ok().and_then(|said| serde_json::from_slice(&said.stdout).ok()).unwrap_or_default();
    [SCREEN, MICROPHONE].map(|kind| has(&all, kind))
}

/// Whether one of these goes on. One that only draws how loud the music is hears no microphone.
fn has(all: &Value, kind: &str) -> bool {
    let is_so = |one: &Value| {
        let (info, about) = (&one["info"], &one["info"]["props"]);
        let of_a_speaker = ["stream.monitor", "stream.capture.sink"].iter().any(|name| about[name] == true);
        about["media.class"] == kind && info["state"] == "running" && !of_a_speaker
    };
    all.as_array().is_some_and(|all| all.iter().any(is_so))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_recording_is_known_while_it_goes_on() {
        let stream = |kind: &str, state: &str| json!({"id": 60, "type": "PipeWire:Interface:Node", "info": {"state": state, "props": {"media.class": kind}}});
        let all = |streams: &[Value]| {
            [&[json!({"id": 0, "info": {"name": "pipewire-0"}}), json!({"id": 1, "info": null})], streams]
                .concat()
                .into()
        };
        let both = all(&[stream(MICROPHONE, "running"), stream(SCREEN, "suspended")]);
        assert_eq!((has(&both, MICROPHONE), has(&both, SCREEN)), (true, false));
        assert!(!has(&all(&[]), MICROPHONE) && !has(&Value::Null, MICROPHONE));
        let mut meter = stream(MICROPHONE, "running");
        meter["info"]["props"]["stream.monitor"] = true.into();
        assert!(!has(&all(&[meter]), MICROPHONE), "it's of what the speakers play");
    }
}
