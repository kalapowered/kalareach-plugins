// SPDX-License-Identifier: Apache-2.0

//! An editor that draws and asks as nano does, and one that does as macOS's pico.

use kr_plugin::api::{Row, Screen};
use std::cell::RefCell;
use std::rc::Rc;

/// What nano asks for a file to read, first without a buffer of its own and then with one.
pub const ENGLISH: [&str; 2] =
    ["File to insert [from ./] :", "File to read into new buffer [from ./] :"];
pub const GERMAN: [&str; 2] =
    ["Datei einfügen [von ./] :", "In neuen Puffer einzulesende Datei [von ./] :"];

#[derive(Clone, Copy, PartialEq)]
pub enum Asks {
    Nothing,
    Read,
    Command,
    Save,
    Name,
}

pub struct Editor {
    pub pico: bool,
    pub words: [&'static str; 2],
    pub new_buffer: bool,
    /// It was built to have one file open, so that nothing switches that on.
    pub one_file: bool,
    /// It is set up without its key rows.
    pub no_keys: bool,
    /// It says from the second file on which one shows, in place of its name.
    pub several: bool,
    pub cannot_save: bool,
    /// It doesn't get to its question.
    pub slow: bool,
    /// It has left.
    pub gone: bool,
    /// And without saving what was open.
    pub discarded: bool,
    pub modified: bool,
    /// Each file that it has open, with its text. The last one shows.
    pub open: Vec<(String, String)>,
    /// The files on its computer.
    pub disk: Vec<(&'static str, &'static str)>,
    pub asks: Asks,
    pub typed: String,
    pub message: &'static str,
}

pub type Shared = Rc<RefCell<Editor>>;

impl Editor {
    pub fn nano(file: &str) -> Editor {
        Editor {
            pico: false,
            words: ENGLISH,
            new_buffer: false,
            one_file: false,
            no_keys: false,
            several: false,
            cannot_save: false,
            slow: false,
            gone: false,
            discarded: false,
            modified: false,
            open: vec![(file.to_owned(), String::new())],
            disk: Vec::new(),
            asks: Asks::Nothing,
            typed: String::new(),
            message: "",
        }
    }

    pub fn pico(file: &str) -> Editor {
        Editor { pico: true, ..Editor::nano(file) }
    }

    pub fn shared(self) -> Shared {
        Rc::new(RefCell::new(self))
    }

    pub fn text(&self) -> &str {
        &self.open.last().unwrap().1
    }

    pub fn files(&self) -> Vec<&str> {
        self.open.iter().map(|(file, _)| file.as_str()).collect()
    }

    pub fn reads(&mut self, screen: &mut Screen, bytes: &[u8]) {
        let mut rest = String::from_utf8(bytes.to_vec()).unwrap();
        self.message = "";
        while !rest.is_empty() {
            let key = if rest.starts_with("\x1bf") {
                "\x1bf"
            } else {
                &rest[..rest.chars().next().unwrap().len_utf8()]
            };
            let key = key.to_owned();
            rest.drain(..key.len());
            self.key(&key);
        }
        self.draw(screen);
    }

    fn key(&mut self, key: &str) {
        match (self.asks, key) {
            (Asks::Nothing, "\x12") => self.asks = Asks::Read,
            (Asks::Nothing, "\x14") => self.asks = Asks::Command,
            (Asks::Nothing, "\x18") if self.open.len() > 1 => drop(self.open.pop()),
            (Asks::Nothing, "\x18") if self.slow => {}
            (Asks::Nothing, "\x18") if self.modified => self.asks = Asks::Save,
            (Asks::Nothing, "\x18") => self.gone = true,
            (Asks::Nothing, key) => {
                self.modified = true;
                self.open.last_mut().unwrap().1.push_str(key);
            }
            (_, "\x03") => self.asks = Asks::Nothing,
            (Asks::Command, key) => panic!("{key} went to the shell"),
            (Asks::Read, "\x1bf") if self.one_file => {}
            (Asks::Read, "\x1bf") => self.new_buffer = !self.new_buffer,
            (Asks::Read, "\r") => {
                let file = std::mem::take(&mut self.typed);
                assert!(self.new_buffer, "{file} went into the open file");
                let there = self.disk.iter().find(|(name, _)| *name == file);
                self.message = if there.is_some() { "Read 1 line" } else { "New File" };
                self.open.push((file, there.map_or("", |(_, text)| *text).to_owned()));
                self.several = true;
                (self.asks, self.modified) = (Asks::Nothing, false);
            }
            (Asks::Read, key) => self.typed.push_str(key),
            (Asks::Save, "y") => {
                self.asks = Asks::Name;
                self.typed.clone_from(&self.open.last().unwrap().0);
            }
            // The changes are lost.
            (Asks::Save, "n") => (self.gone, self.discarded) = (true, true),
            (Asks::Save, _) => {}
            (Asks::Name, "\r") => {
                let name = std::mem::take(&mut self.typed);
                if self.cannot_save {
                    (self.asks, self.message) = (Asks::Nothing, "Cannot open file for writing");
                } else {
                    self.open.last_mut().unwrap().0 = name;
                    self.gone = true;
                }
            }
            (Asks::Name, "\x05") => {}
            (Asks::Name, "\x7f") => drop(self.typed.pop()),
            (Asks::Name, key) => self.typed.push_str(key),
        }
    }

    pub fn draw(&self, screen: &mut Screen) {
        let (file, text) = self.open.last().unwrap();
        let modified = if self.modified { "  Modified" } else { "" };
        let mut rows = vec![String::new(); 24];
        if !self.gone {
            rows[0] = match self.pico {
                true => format!("  UW PICO 5.09       File: {file}{modified}"),
                false if self.several => {
                    format!("  [{0}/{0}]              {file}{modified}", self.open.len())
                }
                false => format!("  GNU nano 8.7       {file}{modified}"),
            };
            let first = 1 + usize::from(self.pico);
            for (at, line) in text.split('\r').enumerate() {
                line.clone_into(&mut rows[first + at]);
            }
            let line = text.split('\r').next_back().unwrap();
            screen.cursor =
                ((first + text.split('\r').count() - 1) as u16, line.chars().count() as u16);
            let bottom = if self.no_keys { 23 } else { 21 };
            rows[bottom] = match self.asks {
                Asks::Nothing if self.message.is_empty() => String::new(),
                Asks::Nothing => format!("            [ {} ]", self.message),
                Asks::Read => {
                    format!("{} {}", self.words[usize::from(self.new_buffer)], self.typed)
                }
                Asks::Command => "Command to execute: ".to_owned(),
                Asks::Save => {
                    "Save modified buffer (ANSWERING \"No\" WILL DESTROY CHANGES) ?".to_owned()
                }
                Asks::Name => format!("File Name to write : {}", self.typed),
            };
            if self.asks != Asks::Nothing {
                screen.cursor = (bottom as u16, 40);
            }
            let keys = match self.asks {
                _ if self.no_keys => None,
                Asks::Save => Some(["             Y Yes", "^C Cancel    N No"]),
                _ => Some(["^G Help      ^O Write Out", "^X Exit      ^R Read File"]),
            };
            for (row, keys) in (22..).zip(keys.into_iter().flatten()) {
                keys.clone_into(&mut rows[row]);
            }
        }
        let rows = rows.into_iter().map(|text| Row { text, ..Row::default() });
        screen.rows = (0..).zip(rows).filter(|(_, row)| !row.text.is_empty()).collect();
    }
}
