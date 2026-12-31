// SPDX-License-Identifier: Apache-2.0

//! The buttons while Claude Code is in front, and what each does.

use crate::follow::{Changed, Follow, Msg};
use crate::held::{self, By};
use crate::say::{How, UNTAKEN};
use crate::shown::{Turn, Wished};
use crate::{drive, say, screen};
use kr_plugin::api::Did;
use kr_plugin::api::talk::{Choice, Does, PaletteCommand, What, Why};
use kr_plugin::buttons::{START, new_conversation, summarise, tap_again};
use kr_plugin::time::{Duration, now};
use kr_plugin::{no, spawn};
use std::rc::Rc;

/// The person's own commands and skills come after ours.
const OWN: u32 = 20;
/// A tap this soon after Ultracode has changed was meant for the button as it was before: the second
/// of two taps, or one while somebody changed it at the desk.
const JUST: Duration = Duration::from_secs(2);

impl Follow {
    pub fn palette(&self) {
        if self.connected.is_none() {
            return;
        }
        let stop = button("stop", "Stop", "Esc", Does::Run, 0);
        let commands = if self.sign_in.is_some() {
            vec![button_back()]
        } else if !self.asks.is_empty() {
            vec![stop]
        } else if self.working.is_some() {
            [stop, self.mode_picker(1)].into_iter().chain(self.ultracode_button(2)).collect()
        } else if self.listed {
            self.resting()
        } else {
            return;
        };
        self.cx.commands(commands);
    }

    /// A phone that is new sees the first four at once, and the others after a swipe.
    fn resting(&self) -> Vec<PaletteCommand> {
        let mut commands = Vec::new();
        let now = self.catalog.models.iter().find(|model| model.full == self.model);
        if !self.catalog.models.is_empty() {
            let choices = self.catalog.models.iter();
            let choices = choices.map(|model| pick(&model.id, &model.name, &model.about)).collect();
            let now = now.map(|model| model.id.clone());
            commands.push(setting("model", "Model", "/model", choices, now, 0));
        }
        if let Some(model) = now.filter(|model| !model.efforts.is_empty()) {
            let choices = model.efforts.iter().filter_map(|level| {
                let name = effort_name(level)?;
                Some(pick(level, name, ""))
            });
            let known = (!self.effort.is_empty()).then(|| self.effort.clone());
            commands.push(setting("effort", "Effort", "/effort", choices.collect(), known, 2));
        }
        commands.push(self.mode_picker(1));
        commands.extend(self.ultracode_button(3));
        // Claude Code itself does both without a question.
        let [new, compact] = match self.empty {
            true => [
                button("new", "New conversation", "/clear", Does::Run, 4),
                button("compact", "Summarise", "/compact", Does::Run, 5),
            ],
            false => [
                PaletteCommand { order: 4, ..new_conversation("/clear", &self.new_leaves()) },
                PaletteCommand { order: 5, ..summarise("Claude") },
            ],
        };
        commands.extend([new, compact]);
        commands.push(button("review", "Review changes", "/review", Does::Run, 6));
        // What they show is read on the phone: one prints it, the other opens it as a card.
        commands.push(button("context", "Context", "/context", Does::Run, 7));
        commands.push(button("usage", "Usage", "/usage", Does::Run, 8));
        if !self.past.is_empty() {
            let does = Does::Pick { choices: self.past.clone(), now: None };
            commands.push(button("resume", "Resume", "/resume", does, 9));
        }
        commands.push(button("init", "Set up CLAUDE.md", "/init", Does::Run, 10));
        for (number, own) in self.catalog.commands.iter().enumerate() {
            let does = if own.takes.is_empty() {
                Does::Run
            } else {
                Does::Fill { hint: own.takes.clone() }
            };
            // The apps have skills in the row of buttons only once they are used.
            let kind = if own.skill { "skill" } else { "cmd" };
            let id = format!("{kind}/{}", own.name);
            let hint = format!("/{}", own.name);
            commands.push(button(&id, &own.name, &hint, does, OWN + number as u32));
        }
        commands
    }

    /// What becomes of this conversation, and of what works for it, once there is a new one.
    fn new_leaves(&self) -> String {
        let count =
            |agents: bool| self.background.iter().filter(|task| task.agent == agents).count();
        let named = |count: usize, one: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            all => Some(format!("{all} {one}s")),
        };
        let all = [named(count(true), "subagent"), named(count(false), "command")];
        let all: Vec<String> = all.into_iter().flatten().collect();
        let back = "Resume brings this one back.";
        match self.background.len() {
            0 => back.to_owned(),
            1 => format!("{} goes on, and reports to the new one. {back}", all.concat()),
            _ => format!("{} go on, and report to the new one. {back}", all.join(" and ")),
        }
    }

    /// What the button does says whether it is on. While that isn't known, it is a choice of both.
    fn ultracode_button(&self, order: u32) -> Option<PaletteCommand> {
        let now = self.catalog.models.iter().find(|model| model.full == self.model)?;
        // Claude Code has it for the models that take this effort, whichever is on.
        if !self.catalog.ultracode || !now.efforts.iter().any(|level| level == "xhigh") {
            return None;
        }
        let id = "ultracode";
        Some(match self.ultracode {
            Some(true) => {
                button(id, "Turn off Ultracode", "/effort ultracode off", Does::Run, order)
            }
            Some(false) => {
                // Whoever doesn't know the word is told before the tap.
                let hint = "/effort ultracode, uses more tokens";
                button(id, "Turn on Ultracode", hint, Does::Run, order)
            }
            None => {
                let about = "Plans workflows for every task, and uses more tokens";
                let choices = vec![pick("on", "On", about), pick("off", "Off", "")];
                button(id, "Ultracode", "/effort", Does::Pick { choices, now: None }, order)
            }
        })
    }

    fn mode_picker(&self, order: u32) -> PaletteCommand {
        // "Never asks" is only there in a Claude Code that was started with it.
        let modes = screen::MODES.iter().filter(|(id, ..)| {
            *id != "bypassPermissions" || self.mode == "bypassPermissions" || self.bypass
        });
        let choices = modes.map(|(id, _, name, about)| pick(id, name, about)).collect();
        let now = (!self.mode.is_empty()).then(|| self.mode.clone());
        setting("mode", "Mode", "", choices, now, order)
    }

    pub async fn command(&mut self, command: &str, value: Option<&str>, wish: Wished) {
        if let Some(why) = self.may_run(command).await {
            return wish.say(no(Why::NotNow, why));
        }
        let value = value.unwrap_or_default();
        match command {
            "stop" => self.stop(By::Button, Some(wish)).await,
            "mode" => self.change_mode(value, wish),
            "model" => self.change_model(value, wish),
            "effort" => self.change_effort(value, wish),
            "ultracode" => self.change_ultracode(value, wish),
            _ => self.press_button(command, value, wish).await,
        }
    }

    /// Why no button can be pressed now, if something stands in its way.
    async fn may_run(&mut self, command: &str) -> Option<&'static str> {
        // Also for Stop: its key would reach another conversation, or close the list.
        if let Some(why) = self.elsewhere().await {
            Some(why)
        } else if command == "stop" {
            None
        } else if self.card.up() || !screen::input(&self.screen.rows()) {
            // The card comes a moment after what it shows, and no key of a button may answer that.
            Some("Claude Code asks something in Terminal. Answer that first.")
        } else if !self.asks.is_empty() {
            Some("Claude Code waits for your answer first.")
        } else if self.working.is_some() && !matches!(command, "mode" | "ultracode") {
            Some("Wait until Claude Code is done.")
        } else {
            None
        }
    }

    /// A button that types a command of Claude Code. The phone hears of it once the keys are in, or
    /// why they are not.
    async fn press_button(&mut self, command: &str, value: &str, wish: Wished) {
        let own = ["cmd/", "skill/"].iter().find_map(|id| command.strip_prefix(id));
        let typed = match command {
            // A phone may still show the button that asks nothing.
            "new" | "compact" if !self.empty && value != START => {
                let name = if command == "new" { "New conversation" } else { "Summarise" };
                return wish.say(tap_again(name));
            }
            "new" => "/clear".to_owned(),
            "compact" => "/compact".to_owned(),
            "review" => "/review".to_owned(),
            "init" => "/init".to_owned(),
            "context" => "/context".to_owned(),
            "usage" => "/usage".to_owned(),
            "resume" if self.past.iter().any(|one| one.id == value) => {
                format!("/resume {value}")
            }
            _ => match own {
                Some(name) if self.catalog.commands.iter().any(|own| own.name == name) => {
                    format!("/{name} {value}").trim_end().to_owned()
                }
                _ => {
                    return wish.say(no(Why::Unsupported, "That button isn't there any more."));
                }
            },
        };
        if let Some(why) = self.held().await {
            return wish.say(no(Why::NotNow, why));
        }
        self.presses(&typed);
        // The others leave a note of their own in the conversation.
        let note = match command {
            "review" => Some("Review changes"),
            "init" => Some("Set up CLAUDE.md"),
            _ => own,
        };
        let note = note.map(str::to_owned);
        let (me, screen, stops) = (self.me.clone(), self.screen.clone(), self.stops);
        spawn(async move {
            let did = match screen.turn_for(&wish).await {
                Some(screen) => match held::now_of(&me).await {
                    Some(now) if now.stops != stops => no(Why::NotNow, UNTAKEN),
                    Some(now) if now.elsewhere.is_some() => {
                        no(Why::NotNow, now.elsewhere.unwrap_or_default())
                    }
                    Some(now) => {
                        let how = How { draft: now.draft, idle: now.idle, now: false };
                        say::did(held::type_told(&screen, &me, None, (&typed, &[]), how).await)
                    }
                    None => no(Why::Gone, "Claude Code isn't there any more."),
                },
                None => no(Why::NotNow, "Claude Code is busy. Try again."),
            };
            if let Some(me) = me.upgrade() {
                let changed = match did {
                    Did::Done => note.map(Changed::Pressed),
                    _ => Some(Changed::NotTyped(typed)),
                };
                if let Some(changed) = changed {
                    let _ = me.send(Msg::Changed(changed));
                }
            }
            wish.say(did);
        });
    }

    fn change_mode(&mut self, mode: &str, wish: Wished) {
        if !screen::MODES.iter().any(|(id, ..)| *id == mode) {
            return wish.say(no(Why::Unsupported, "That mode isn't there."));
        }
        let mode = mode.to_owned();
        self.pick("mode", wish, async move |screen, _| {
            let from = drive::mode(&screen, &mode).await?;
            Some(Changed::Mode { from, to: mode })
        })
    }

    fn change_model(&mut self, id: &str, wish: Wished) {
        let Some(model) = self.catalog.models.iter().find(|model| model.id == id).cloned() else {
            return wish.say(no(Why::Unsupported, "That model isn't there."));
        };
        self.presses("/model");
        self.pick("model", wish, async move |screen, at| {
            drive::model(&screen, &model.name, at).await?;
            Some(Changed::Model { full: model.full, name: model.name })
        })
    }

    fn change_effort(&mut self, level: &str, wish: Wished) {
        if effort_name(level).is_none() {
            return wish.say(no(Why::Unsupported, "That effort isn't there."));
        }
        let level = level.to_owned();
        self.presses("/effort");
        self.pick("effort", wish, async move |screen, at| {
            drive::effort(&screen, &level, at).await?;
            Some(Changed::Effort(level))
        })
    }

    fn change_ultracode(&mut self, value: &str, wish: Wished) {
        let on = match (value, self.ultracode) {
            ("on", _) => true,
            ("off", _) => false,
            ("", Some(is)) => {
                if self.ultracode_changed.is_some_and(|at| at.elapsed() < JUST) {
                    let is = if is { "on" } else { "off" };
                    return wish.say(no(Why::NotNow, format!("Ultracode is {is} already.")));
                }
                !is
            }
            _ => {
                return wish.say(no(Why::NotNow, "Choose On or Off."));
            }
        };
        self.presses("/effort");
        self.pick("Ultracode", wish, async move |screen, at| {
            drive::ultracode(&screen, on, at).await?;
            Some(Changed::Ultracode(on))
        })
    }

    /// Works a picker of Claude Code away from this task, and says so if it didn't go.
    fn pick(
        &mut self,
        what: &'static str,
        wish: Wished,
        work: impl AsyncFnOnce(Rc<Turn>, How) -> Option<Changed> + 'static,
    ) {
        let draft = self.draft();
        // A line that somebody left stays in the prompt, and is still theirs after this.
        if !draft {
            self.submitted = now();
        }
        let how = How { draft, idle: self.working.is_none(), now: false };
        let (me, screen) = (self.me.clone(), self.screen.clone());
        spawn(async move {
            let Some(turn) = screen.turn_for(&wish).await.map(Rc::new) else {
                return wish.say(no(Why::NotNow, "Claude Code is busy. Try again."));
            };
            wish.say(match work(turn, how).await {
                Some(changed) => {
                    if let Some(me) = me.upgrade() {
                        let _ = me.send(Msg::Changed(changed));
                    }
                    Did::Done
                }
                None => {
                    let rows = screen.rows();
                    let why = screen::no_ultracode(&rows).filter(|_| what == "Ultracode");
                    // Shift+Tab may have stopped half way round.
                    let at = screen::mode(&rows).filter(|_| what == "mode");
                    let now_at = screen::MODES.iter().find(|(id, ..)| Some(*id) == at);
                    let now_at = now_at.map_or(String::new(), |(_, _, name, _)| {
                        format!(" It is \u{201c}{name}\u{201d} now.")
                    });
                    let what = if what == "Ultracode" { what } else { &format!("The {what}") };
                    let text = why.unwrap_or_else(|| {
                        format!("{what} didn't change.{now_at} Try it in Terminal.")
                    });
                    // To the phone that asked, and not into the conversation, where it would stay.
                    no(Why::NotNow, text)
                }
            });
        });
    }

    pub fn changed(&mut self, changed: Changed) {
        match changed {
            Changed::Mode { from, to } => self.picked_mode(from, to),
            Changed::Model { full, name } => {
                self.model = full;
                self.note(format!("Model: {name}"));
            }
            Changed::Effort(level) => {
                self.note(format!("Effort: {}", effort_name(&level).unwrap_or(&level)));
                self.effort = level;
            }
            // Claude Code's own words about it are in the conversation, as after a change at the
            // desk.
            Changed::Ultracode(on) => self.set_ultracode(Some(on)),
            Changed::Pressed(note) => self.note(note),
            // Should the person type it at the desk now, it is theirs.
            Changed::NotTyped(command) => self.not_pressed(&command),
        }
        self.palette();
    }

    fn note(&self, text: String) {
        self.cx.put(format!("set:{}", now()), What::Note { text, bad: false });
    }
}

fn effort_name(level: &str) -> Option<&'static str> {
    match level {
        "low" => Some("Low"),
        "medium" => Some("Medium"),
        "high" => Some("High"),
        "xhigh" => Some("Very high"),
        "max" => Some("Maximum"),
        _ => None,
    }
}

fn pick(id: &str, name: &str, detail: &str) -> Choice {
    Choice { id: id.to_owned(), name: name.to_owned(), detail: detail.to_owned() }
}

/// The button while a sign-in code is asked: the same key as Stop, which there goes back.
pub fn button_back() -> PaletteCommand {
    button("stop", "Cancel sign-in", "Esc", Does::Run, 0)
}

fn button(id: &str, name: &str, hint: &str, does: Does, order: u32) -> PaletteCommand {
    PaletteCommand {
        id: id.to_owned(),
        name: name.to_owned(),
        hint: hint.to_owned(),
        icon: picture(id).to_owned(),
        does,
        order,
    }
}

/// A choice, with what holds now in the name of its button once that is known.
fn setting(
    id: &str,
    name: &str,
    hint: &str,
    choices: Vec<Choice>,
    now: Option<String>,
    order: u32,
) -> PaletteCommand {
    let held = choices.iter().find(|choice| Some(&choice.id) == now.as_ref());
    let name = held.map_or(name.to_owned(), |held| format!("{name}: {}", held.name));
    button(id, &name, hint, Does::Pick { choices, now }, order)
}

fn picture(id: &str) -> &str {
    match id {
        "stop" => "stop",
        "model" => "model",
        "mode" => "plan",
        "new" => "new",
        "compact" => "compact",
        "review" => "review",
        "resume" => "resume",
        "init" => "file",
        "effort" | "context" | "usage" => id,
        "ultracode" => "boost",
        own if own.starts_with("cmd/") || own.starts_with("skill/") => "run",
        _ => "",
    }
}
