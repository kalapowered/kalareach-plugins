// SPDX-License-Identifier: Apache-2.0

//! What each tool does.

use super::call::{By, Gives};
use super::{End, Nudge, Work};
use crate::claude::app::{Mode, switch_mode};
use crate::claude::page::Line;
use crate::claude::tools::{self, Call, Change};
use crate::run::{self, Running};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// How long a command runs before its time is shown.
const LONG: Duration = Duration::from_secs(3);

impl Work {
    pub fn command(&mut self, command: &str, asks: bool) -> Result<(), End> {
        let folder = self.path("");
        let mut call = tools::command(command, &folder, asks, &self.nudge);
        let allowed = self.begin_call(&mut call)?;
        if allowed.by == By::Person && allowed.choice == 2 {
            self.app.with(|state| switch_mode(&self.app, state, Mode::Auto));
        }
        let nudge = self.nudge.clone();
        let over = move |_: &Arc<Running>, output: &str, code| {
            // The turn may be long gone.
            let _ = nudge.send(Nudge::Over(output.trim_end().to_owned(), code));
        };
        let running = run::start(command, &folder, |_| {}, over);
        let (output, code) = loop {
            match self.wait(Duration::from_millis(500)) {
                Ok(Some(Nudge::Over(output, code))) => break (output, code),
                Ok(_) if allowed.began.elapsed() > LONG => self.app.with(|state| {
                    let time = format!("Running… ({}s)", allowed.began.elapsed().as_secs());
                    let block = &mut state.blocks[allowed.place];
                    block.truncate(1);
                    block.push(Line::new("  ⎿  ", &time));
                    block.push(Line::new("     ", "(ctrl+b to run in background)"));
                }),
                Ok(_) => {}
                Err(end) => {
                    running.stop();
                    self.stopped_at(&allowed);
                    self.interrupted("user", "stop");
                    self.app.with(|state| {
                        let id = [("message.content.0.tool_use_id", json!(allowed.id))];
                        state.session.record("stopped-call", id);
                        state.session.record("stopped-at-tool", []);
                    });
                    return Err(end);
                }
            }
        };
        let mut rows: Vec<&str> = output.lines().take(3).collect();
        let more = output.lines().count().saturating_sub(3);
        let more = format!("… +{more} lines (ctrl+o to expand)");
        if output.lines().count() > 3 {
            rows.push(&more);
        }
        let error = format!("Error: Exit code {code}");
        if code != 0 {
            rows.insert(0, &error);
        }
        let shown = if rows.is_empty() { "(No output)".into() } else { rows.join("\n") };
        let text = match (code, output.is_empty()) {
            (0, true) => "(Bash completed with no output)".to_owned(),
            (0, false) => output.clone(),
            _ => format!("Exit code {code}\n{output}").trim_end().to_owned(),
        };
        let gives = Gives {
            title: String::new(),
            shown: vec![Line::new("  ⎿  ", &shown)],
            value: if code == 0 {
                json!({
                    "stdout": output, "stderr": "", "interrupted": false, "isImage": false,
                    "noOutputExpected": output.is_empty(),
                })
            } else {
                json!(format!("Error: Exit code {code}\n{output}").trim_end())
            },
            text,
        };
        self.result(&call, &allowed, gives);
        Ok(())
    }

    pub fn change(&mut self, change: &Change) -> Result<(), End> {
        let mut call = change.call(true, &self.nudge);
        let shown = change.shown("      ");
        let allowed = self.begin_call(&mut call)?;
        if allowed.by == By::Person && allowed.choice == 1 {
            self.app.with(|state| switch_mode(&self.app, state, Mode::AcceptEdits));
        }
        let name = change.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let path = change.path.to_string_lossy();
        let lines = change.new.lines().count();
        let some = |count: usize| format!("{count} line{}", if count == 1 { "" } else { "s" });
        let (about, text) = match &change.old {
            Some(old) => (
                format!("Added {}, removed {}", some(lines), some(old.lines().count())),
                format!("The file {path} has been updated successfully."),
            ),
            None => (
                format!("Wrote {} to {name}", some(lines)),
                format!("File created successfully at: {path}"),
            ),
        };
        let gives = match change.make() {
            Ok(value) => {
                let mut rows = vec![Line::new("  ⎿  ", &about)];
                rows.extend(shown);
                Gives { title: String::new(), shown: rows, text, value }
            }
            Err(why) => Gives {
                title: String::new(),
                shown: vec![Line::new("  ⎿  ", &format!("Error: {why}"))],
                value: json!(format!("Error: {why}")),
                text: why,
            },
        };
        self.result(&call, &allowed, gives);
        Ok(())
    }

    pub fn question(&mut self, text: &str, choices: &[String]) -> Result<(), End> {
        let mut call = tools::question(text, choices, &self.nudge);
        let allowed = self.begin_call(&mut call)?;
        let answer = match allowed.by {
            By::Person => allowed.words.clone(),
            _ => allowed.input["answers"][text].as_str().unwrap_or_default().to_owned(),
        };
        let gives = Gives {
            title: "Answered Claude's questions:".into(),
            shown: vec![Line::new("  ⎿  ", &format!("· {text} → {answer}"))],
            text: format!(
                "Your questions have been answered: \"{text}\"=\"{answer}\". \
                 You can now continue with these answers in mind."
            ),
            value: json!({ "questions": call.input["questions"], "answers": { text: answer } }),
        };
        self.result(&call, &allowed, gives);
        self.chosen = Some(answer);
        Ok(())
    }

    /// Writes the plan into its file, as the real one does, and then asks about it.
    pub fn plan(&mut self, plan: &str) -> Result<(), End> {
        let file = self.app.with(|state| {
            state.session.config.join("plans").join(format!("{}.md", state.session.id))
        });
        let change = Change { path: file.clone(), old: None, new: format!("{plan}\n") };
        let mut call = change.call(false, &self.nudge);
        call.title = "Updated plan".into();
        let allowed = self.begin_call(&mut call)?;
        let value = change.make().unwrap_or_else(|why| panic!("{}: {why}", file.display()));
        let shown = vec![Line::new("  ⎿  ", "/plan to preview")];
        let text = format!("File created successfully at: {}", file.to_string_lossy());
        self.result(&call, &allowed, Gives { title: String::new(), shown, text, value });

        let mut call = tools::plan(plan, &file, &self.nudge);
        let allowed = self.begin_call(&mut call)?;
        if allowed.by == By::Person {
            let mode = if allowed.choice == 0 { Mode::Auto } else { Mode::Default };
            self.app.with(|state| switch_mode(&self.app, state, mode));
        }
        let mut shown =
            vec![Line::new("  ⎿  ", &format!("Plan saved to: {}", file.to_string_lossy()))];
        shown.extend(plan.lines().map(|line| Line::new("     ", line)));
        let gives = Gives {
            title: "Approved Claude's plan".into(),
            shown,
            text: format!(
                "User has approved your plan. You can now start coding.\n\n## Approved Plan:\n{plan}"
            ),
            value: json!({ "plan": plan, "isAgent": false, "filePath": file.to_string_lossy() }),
        };
        self.result(&call, &allowed, gives);
        Ok(())
    }

    /// A tool that this agent doesn't have. A hook may say something about it all the same.
    pub fn other_tool(&mut self, name: &str) -> Result<(), End> {
        let mut call = Call {
            tool: name.to_owned(),
            input: json!({}),
            title: format!("{name}()"),
            asks: None,
            offers: Value::Null,
            yes: 0,
        };
        let allowed = self.begin_call(&mut call)?;
        self.denied(&allowed, &format!("No such tool available: {name}"), "PreToolUse");
        Ok(())
    }
}
