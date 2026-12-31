//! Whether a program captures the screen or listens to a microphone. On Wayland all of that goes through `PipeWire`, so
//! this asks the tool that comes with it. Without `PipeWire` the answer is no.

use std::process::Command;

use serde_json::Value;

/// The kind of stream that the desktop gives to a program that records or shares the screen.
const SCREEN: &str = "Stream/Output/Video";
/// The kind of stream that a program gets from a microphone, or from something like one.
const MICROPHONE: &str = "Stream/Input/Audio";

/// Whether a program captures the screen, and whether one listens to a microphone.
pub fn recorded() -> [bool; 2] {
    let mut dump = Command::new("timeout");
    dump.args(["5", "pw-dump", "--no-colors"]);
    let all = sofya_kernel::output(&mut dump)
        .ok()
        .and_then(|said| serde_json::from_slice(&said.stdout).ok())
        .unwrap_or_default();
    [SCREEN, MICROPHONE].map(|kind| has(&all, kind))
}

/// Whether there's such a stream. A program that only shows how loud the music is doesn't count as listening.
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
