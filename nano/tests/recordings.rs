// SPDX-License-Identifier: Apache-2.0

//! What is read from recordings of nano and of macOS's pico. `<name>.screens` has the screen after so
//! many bytes, `<name>.txt` what phones show of it. Run with `KR_BLESS=1` to write that again.

use kr_nano::screen::Reader;
use kr_plugin::View;
use kr_plugin::api::{Row, Screen};
use std::fmt::Write as _;

#[test]
fn reads_recordings() {
    for name in ["nano", "pico", "pico-help"] {
        let folder = format!("{}/tests/recordings", env!("CARGO_MANIFEST_DIR"));
        let screens = std::fs::read_to_string(format!("{folder}/{name}.screens")).unwrap();
        let mut text = String::new();
        for screen in screens.split("== after ").skip(1) {
            let (head, rows) = screen.split_once('\n').unwrap();
            let (after, cursor) = head.split_once(" bytes, cursor ").unwrap();
            let (row, column) = cursor.split_once(' ').unwrap();
            let rows = rows.lines().map(|row| row[1..].to_owned());
            let rows = rows.map(|text| Row { text, ..Row::default() });
            let screen = Screen {
                cols: 80,
                lines: 24,
                rows: (0..).zip(rows).collect(),
                cursor: (row.parse().unwrap(), column.parse().unwrap()),
                ..Screen::default()
            };
            writeln!(text, "== after {after} bytes").unwrap();
            shows(&mut text, &View::of(screen));
        }
        let expected = format!("{folder}/{name}.txt");
        if std::env::var_os("KR_BLESS").is_some() {
            std::fs::write(&expected, &text).unwrap();
        }
        assert_eq!(text, std::fs::read_to_string(&expected).unwrap_or_default(), "{name}");
    }
}

fn shows(text: &mut String, view: &View) {
    let Some(nano) = Reader::new(true).read(view) else { return text.push_str("not nano\n") };
    let cursor = nano.cursor.map(|(row, column)| (row - nano.first, column));
    let (title, status) = (&nano.title, &nano.status);
    let (first, prompt) = (nano.first, nano.prompt);
    writeln!(
        text,
        "title {title:?}, status {status:?}, cursor {cursor:?}, top {first}, {prompt:?}"
    )
    .unwrap();
    for row in nano.first..=nano.last {
        writeln!(text, "|{}", view.row(row)).unwrap();
    }
}
