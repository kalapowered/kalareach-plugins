// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

/// What the real one wrote and said, one of each kind.
pub struct Shapes(Value);

impl Shapes {
    pub fn new() -> Shapes {
        let recorded = include_str!("../../recordings/claude.json");
        Shapes(serde_json::from_str(recorded).expect("a recording is JSON"))
    }

    /// A line of a transcript.
    pub fn record(&self, name: &str) -> Value {
        self.find("record", name)
    }

    /// What a hook gets.
    pub fn hook(&self, name: &str) -> Value {
        self.find("hook", name)
    }

    /// What it writes down about itself while it runs.
    pub fn process(&self) -> Value {
        self.0["process"].clone()
    }

    /// The answer to `initialize`.
    pub fn lists(&self) -> Value {
        self.0["lists"].clone()
    }

    pub fn models(&self) -> &[Value] {
        self.0["lists"]["response"]["response"]["models"].as_array().expect("a list of models")
    }

    fn find(&self, kind: &str, name: &str) -> Value {
        self.0[kind].get(name).unwrap_or_else(|| panic!("never recorded: {kind} {name}")).clone()
    }
}
