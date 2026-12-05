//! The list: records newest first, the mark, Enter to put one back, the preview
//! (qp-001 §2.8).

use std::io;
use std::path::Path;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table, TableState};
use ratatui::{DefaultTerminal, Frame};
use time::{OffsetDateTime, UtcOffset};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::clipboard::Clipboard;
use crate::records::{Loaded, Record};

const MARK: &str = "● on clipboard";
const KEYS_LIST: &str = " enter copy again    ↑↓ jk move    p preview    q quit";
const KEYS_PREVIEW: &str = " enter copy again    ↑↓ jk scroll    p close    q quit";
const EMPTY: &str = " No records yet. `qipi copy <file>` makes one.";

/// The time the list was opened, and how to turn an instant into local time. `main` passes
/// the system's local time; tests pass UTC.
pub struct Clock {
    pub now: OffsetDateTime,
    pub to_local: fn(OffsetDateTime) -> OffsetDateTime,
}

/// Local time through `localtime_r`, which is thread-safe and follows the system's zone,
/// summer time included. Falls back to UTC if the system cannot say.
pub fn system_local(instant: OffsetDateTime) -> OffsetDateTime {
    let seconds = instant.unix_timestamp() as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `localtime_r` reads `seconds` and writes only into `tm`, which it fully
    // initialises when it returns non-null.
    let result = unsafe { libc::localtime_r(&seconds, tm.as_mut_ptr()) };
    if result.is_null() {
        return instant;
    }
    // SAFETY: non-null means `tm` was written.
    let tm = unsafe { tm.assume_init() };
    i32::try_from(tm.tm_gmtoff)
        .ok()
        .and_then(|seconds| UtcOffset::from_whole_seconds(seconds).ok())
        .map_or(instant, |offset| instant.to_offset(offset))
}

struct Entry {
    record: Record,
    marked: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Stay,
    Quit,
}

pub struct List {
    entries: Vec<Entry>,
    skipped: usize,
    table: TableState,
    preview: bool,
    /// The first preview line shown.
    scroll: usize,
    /// The preview's width and height at the last draw, for wrapping and for the scroll's
    /// bound.
    view: (u16, u16),
    status: Option<String>,
    clock: Clock,
}

impl List {
    /// The selection starts on the newest record; the mark is computed at once.
    pub fn new(loaded: Loaded, clock: Clock, clipboard: &dyn Clipboard) -> Self {
        let mut table = TableState::default();
        if !loaded.records.is_empty() {
            table.select(Some(0));
        }
        let mut list = List {
            entries: loaded
                .records
                .into_iter()
                .map(|record| Entry {
                    record,
                    marked: false,
                })
                .collect(),
            skipped: loaded.skipped,
            table,
            preview: false,
            scroll: 0,
            view: (0, 0),
            status: None,
            clock,
        };
        list.refresh_mark(clipboard);
        list
    }

    /// Marks every record whose text equals the clipboard's plain-text data, byte for byte.
    pub fn refresh_mark(&mut self, clipboard: &dyn Clipboard) {
        let now = clipboard.read();
        for entry in &mut self.entries {
            entry.marked = now.as_deref() == Some(entry.record.text.as_bytes());
        }
    }

    fn selected(&self) -> Option<&Record> {
        self.table
            .selected()
            .and_then(|i| self.entries.get(i))
            .map(|entry| &entry.record)
    }

    /// Handles one key. These keys and no others: ↑ ↓ k j, Enter, p, q, Ctrl-C. The mark is
    /// recomputed after every press.
    pub fn on_key(&mut self, key: KeyEvent, clipboard: &dyn Clipboard) -> Action {
        if key.kind != KeyEventKind::Press {
            return Action::Stay;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            // Raw mode delivers Ctrl-C as a key, not as an interrupt.
            KeyCode::Char('c') if control => return Action::Quit,
            _ if control => {}
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Up | KeyCode::Char('k') => self.up(),
            KeyCode::Down | KeyCode::Char('j') => self.down(),
            KeyCode::Enter => self.put_back(clipboard),
            KeyCode::Char('p') => self.toggle_preview(),
            _ => {}
        }
        self.refresh_mark(clipboard);
        Action::Stay
    }

    fn up(&mut self) {
        if self.preview {
            self.scroll = self.scroll.saturating_sub(1);
        } else if let Some(i) = self.table.selected() {
            self.table.select(Some(i.saturating_sub(1)));
        }
    }

    fn down(&mut self) {
        if self.preview {
            let lines = self.preview_lines(self.view.0).len();
            let bottom = lines.saturating_sub(usize::from(self.view.1));
            self.scroll = (self.scroll + 1).min(bottom);
        } else if let Some(i) = self.table.selected()
            && i + 1 < self.entries.len()
        {
            self.table.select(Some(i + 1));
        }
    }

    fn toggle_preview(&mut self) {
        if self.selected().is_some() {
            self.preview = !self.preview;
            self.scroll = 0;
        }
    }

    /// §2.2's write and check. Writes no record: the text is already in one.
    fn put_back(&mut self, clipboard: &dyn Clipboard) {
        let Some(record) = self.selected() else {
            return;
        };
        let bytes = record.text.as_bytes();
        let name = sanitize_name(file_name(&record.file));
        let arrived = clipboard.write(bytes) && clipboard.read().as_deref() == Some(bytes);
        self.status = Some(if arrived {
            format!(" {name} is back on the clipboard, checked")
        } else {
            format!(" {name} did not arrive on the clipboard")
        });
    }

    fn short_time(&self, instant: OffsetDateTime) -> String {
        let local = (self.clock.to_local)(instant);
        let today = (self.clock.to_local)(self.clock.now).date();
        if local.date() == today {
            format!("{:02}:{:02}", local.hour(), local.minute())
        } else {
            format!(
                "{}-{:02}-{:02}",
                local.year(),
                u8::from(local.month()),
                local.day()
            )
        }
    }

    fn long_time(&self, instant: OffsetDateTime) -> String {
        let local = (self.clock.to_local)(instant);
        format!(
            "{}-{:02}-{:02} {:02}:{:02}:{:02}",
            local.year(),
            u8::from(local.month()),
            local.day(),
            local.hour(),
            local.minute(),
            local.second()
        )
    }

    /// The preview of the selected record, wrapped to `width` (0 means unwrapped).
    fn preview_lines(&self, width: u16) -> Vec<String> {
        let Some(record) = self.selected() else {
            return Vec::new();
        };
        let session = record
            .session_id
            .as_deref()
            .map_or_else(|| "none".to_owned(), sanitize_name);
        let mut lines = vec![
            format!("directory  {}", sanitize_name(&record.cwd)),
            format!("file       {}", sanitize_name(&record.file)),
            format!("time       {}", self.long_time(record.copied_at)),
            format!("session    {session}"),
            String::new(),
        ];
        lines.extend(preview_text(&record.text));
        lines
            .iter()
            .flat_map(|line| wrap(line, usize::from(width)))
            .collect()
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let [body, status, keys] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());

        if self.entries.is_empty() {
            frame.render_widget(Paragraph::new(EMPTY), body);
        } else if self.preview {
            self.draw_preview(frame, body);
        } else {
            self.draw_table(frame, body);
        }

        let mut notes = Vec::new();
        if let Some(message) = &self.status {
            notes.push(message.clone());
        }
        if self.skipped > 0 {
            let records = if self.skipped == 1 {
                "record"
            } else {
                "records"
            };
            notes.push(format!(
                " {} {records} could not be read and are not shown",
                self.skipped
            ));
        }
        frame.render_widget(Paragraph::new(notes.join("   ")), status);
        let help = if self.preview {
            KEYS_PREVIEW
        } else {
            KEYS_LIST
        };
        frame.render_widget(
            Paragraph::new(help).style(Style::new().add_modifier(Modifier::DIM)),
            keys,
        );
    }

    fn draw_table(&mut self, frame: &mut Frame, area: Rect) {
        let cells: Vec<[String; 3]> = self
            .entries
            .iter()
            .map(|entry| {
                [
                    sanitize_name(last_component(&entry.record.cwd)),
                    sanitize_name(file_name(&entry.record.file)),
                    self.short_time(entry.record.copied_at),
                ]
            })
            .collect();
        let widest = |column: usize, cap: usize| {
            cells
                .iter()
                .map(|row| row[column].width())
                .max()
                .unwrap_or(0)
                .min(cap) as u16
        };
        let widths = [
            Constraint::Length(widest(0, 32)),
            Constraint::Length(widest(1, 48)),
            Constraint::Length(widest(2, 10)),
            Constraint::Fill(1),
        ];
        let rows = cells
            .into_iter()
            .zip(&self.entries)
            .map(|([dir, file, time], entry)| {
                let mark = if entry.marked { MARK } else { "" };
                Row::new([
                    Cell::from(dir),
                    Cell::from(file),
                    Cell::from(time),
                    Cell::from(mark),
                ])
            });
        let table = Table::new(rows, widths)
            .column_spacing(3)
            .highlight_symbol(" > ")
            .highlight_spacing(HighlightSpacing::Always)
            .row_highlight_style(Style::new().add_modifier(Modifier::BOLD));
        frame.render_stateful_widget(table, area, &mut self.table);
    }

    fn draw_preview(&mut self, frame: &mut Frame, area: Rect) {
        self.view = (area.width, area.height);
        let lines = self.preview_lines(area.width);
        let bottom = lines.len().saturating_sub(usize::from(area.height));
        self.scroll = self.scroll.min(bottom);
        let shown: Vec<Line> = lines
            .into_iter()
            .skip(self.scroll)
            .take(usize::from(area.height))
            .map(Line::raw)
            .collect();
        frame.render_widget(Paragraph::new(shown), area);
    }
}

/// Draws and reads keys until q or Ctrl-C. The terminal is set up and restored by the
/// caller.
pub fn run(
    terminal: &mut DefaultTerminal,
    list: &mut List,
    clipboard: &dyn Clipboard,
) -> io::Result<()> {
    loop {
        terminal.draw(|frame| list.draw(frame))?;
        if let Event::Key(key) = event::read()?
            && list.on_key(key, clipboard) == Action::Quit
        {
            return Ok(());
        }
    }
}

fn last_component(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

fn file_name(path: &str) -> &str {
    last_component(path)
}

/// The placeholder for a control character: a C0 control or DEL as its Unicode control
/// picture, any other as U+FFFD.
fn picture(c: char) -> char {
    match u32::from(c) {
        code @ 0x00..=0x1F => char::from_u32(0x2400 + code).unwrap_or('\u{FFFD}'),
        0x7F => '\u{2421}',
        _ => '\u{FFFD}',
    }
}

/// A name in the list or a header field: every control character becomes a placeholder,
/// tab and newline included.
pub fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { picture(c) } else { c })
        .collect()
}

/// The text in the preview: a newline breaks the line, a tab becomes spaces to the next
/// multiple of 8 columns, and every other control character becomes a placeholder. So a
/// CRLF text shows `␍` at each line end.
pub fn preview_text(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| {
            let mut out = String::new();
            let mut column = 0;
            for c in line.chars() {
                if c == '\t' {
                    let spaces = 8 - column % 8;
                    out.extend(std::iter::repeat_n(' ', spaces));
                    column += spaces;
                } else {
                    let shown = if c.is_control() { picture(c) } else { c };
                    column += shown.width().unwrap_or(0);
                    out.push(shown);
                }
            }
            out
        })
        .collect()
}

/// Breaks a line into pieces no wider than `width` columns. 0 means no wrapping.
fn wrap(line: &str, width: usize) -> Vec<String> {
    if width == 0 || line.width() <= width {
        return vec![line.to_owned()];
    }
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut used = 0;
    for c in line.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width && !piece.is_empty() {
            pieces.push(std::mem::take(&mut piece));
            used = 0;
        }
        piece.push(c);
        used += w;
    }
    if !piece.is_empty() {
        pieces.push(piece);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;

    use super::*;
    use crate::clipboard::memory::MemClipboard;
    use crate::records::{self, sample};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use time::Duration;
    use time::macros::datetime;

    const NOW: OffsetDateTime = datetime!(2026-12-05 16:30 UTC);

    fn clock() -> Clock {
        Clock {
            now: NOW,
            to_local: |instant| instant,
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn screen(list: &mut List, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| list.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    fn row_with<'a>(lines: &'a [String], needle: &str) -> &'a String {
        lines
            .iter()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("no line with {needle:?} in {lines:#?}"))
    }

    /// Three records written to and loaded from a temporary directory, so the order is
    /// `load`'s.
    struct Fixture {
        _dir: tempfile::TempDir,
        records: PathBuf,
    }

    fn fixture(extra: &[Record]) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let records = dir.path().join("records");
        let mut all = vec![
            sample(
                "review the parser\n",
                "/w/api-server",
                "/w/api-server/notes/review-the-parser.txt",
                datetime!(2026-12-05 15:40 UTC),
            ),
            sample(
                "next step\n",
                "/w/web-shop",
                "/w/web-shop/notes/next-step.txt",
                datetime!(2026-12-05 16:01 UTC),
            ),
            sample(
                "an older one\n",
                "/w/docs-site",
                "/w/docs-site/draft.txt",
                datetime!(2026-12-04 10:00 UTC),
            ),
        ];
        all.extend_from_slice(extra);
        for (pid, record) in all.iter().enumerate() {
            records::write(&records, record, pid as u32).unwrap();
        }
        Fixture { _dir: dir, records }
    }

    fn open(fixture: &Fixture, clipboard: &dyn Clipboard) -> List {
        List::new(records::load(&fixture.records).unwrap(), clock(), clipboard)
    }

    fn record_files(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn a7_newest_first_with_directory_and_file_names() {
        let f = fixture(&[]);
        let mut list = open(&f, &MemClipboard::new());
        let lines = screen(&mut list, 80, 8);
        assert!(
            lines[0].starts_with(" > "),
            "selection on the newest: {lines:#?}"
        );
        for (row, needles) in [
            ["web-shop", "next-step.txt", "16:01"],
            ["api-server", "review-the-parser.txt", "15:40"],
            ["docs-site", "draft.txt", "2026-12-04"],
        ]
        .iter()
        .enumerate()
        {
            for needle in needles {
                assert!(
                    lines[row].contains(needle),
                    "row {row}: {needle}: {lines:#?}"
                );
            }
        }
        assert!(
            !lines.iter().any(|line| line.contains('●')),
            "nothing matches: {lines:#?}"
        );
    }

    #[test]
    fn a7_mark_on_every_matching_row() {
        let twin = sample(
            "review the parser\n",
            "/w/tools",
            "/w/tools/twin.txt",
            datetime!(2026-12-05 12:00 UTC),
        );
        let f = fixture(&[twin]);
        let mut list = open(&f, &MemClipboard::holding(b"review the parser\n"));
        let lines = screen(&mut list, 80, 8);
        assert!(
            row_with(&lines, "review-the-parser.txt").contains(MARK),
            "{lines:#?}"
        );
        assert!(row_with(&lines, "twin.txt").contains(MARK), "{lines:#?}");
        assert!(
            !row_with(&lines, "next-step.txt").contains(MARK),
            "{lines:#?}"
        );
        assert!(!row_with(&lines, "draft.txt").contains(MARK), "{lines:#?}");
    }

    #[test]
    fn a7_enter_on_an_older_row_puts_it_back_and_adds_no_record() {
        let f = fixture(&[]);
        let clipboard = MemClipboard::holding(b"next step\n");
        let mut list = open(&f, &clipboard);
        let before = record_files(&f.records);
        assert!(row_with(&screen(&mut list, 80, 8), "next-step.txt").contains(MARK));

        list.on_key(key(KeyCode::Down), &clipboard);
        assert_eq!(list.on_key(key(KeyCode::Enter), &clipboard), Action::Stay);

        assert_eq!(clipboard.read().unwrap(), b"review the parser\n");
        let lines = screen(&mut list, 80, 8);
        assert!(
            row_with(&lines, "review-the-parser.txt").contains(MARK),
            "{lines:#?}"
        );
        assert!(
            !row_with(&lines, "next-step.txt").contains(MARK),
            "{lines:#?}"
        );
        assert!(row_with(&lines, "back on the clipboard").contains("review-the-parser.txt"));
        assert_eq!(record_files(&f.records), before);
    }

    #[test]
    fn a7_j_and_k_move_as_the_arrows_do() {
        let f = fixture(&[]);
        let clipboard = MemClipboard::new();
        let mut list = open(&f, &clipboard);
        list.on_key(key(KeyCode::Char('j')), &clipboard);
        assert_eq!(list.table.selected(), Some(1));
        list.on_key(key(KeyCode::Down), &clipboard);
        assert_eq!(list.table.selected(), Some(2));
        list.on_key(key(KeyCode::Char('j')), &clipboard);
        assert_eq!(list.table.selected(), Some(2), "stops at the last row");
        list.on_key(key(KeyCode::Char('k')), &clipboard);
        assert_eq!(list.table.selected(), Some(1));
        list.on_key(key(KeyCode::Up), &clipboard);
        list.on_key(key(KeyCode::Char('k')), &clipboard);
        assert_eq!(list.table.selected(), Some(0), "stops at the first row");
        let lines = screen(&mut list, 80, 8);
        assert!(lines[0].starts_with(" > ") && lines[0].contains("web-shop"));

        // In the preview they scroll, as the arrows do.
        let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        let g = fixture(&[sample(
            &long,
            "/w/long",
            "/w/long/long.txt",
            datetime!(2026-12-05 16:20 UTC),
        )]);
        let mut list = open(&g, &clipboard);
        list.on_key(key(KeyCode::Char('p')), &clipboard);
        let top = screen(&mut list, 60, 12);
        assert!(top[0].starts_with("directory  /w/long"), "{top:#?}");
        list.on_key(key(KeyCode::Char('j')), &clipboard);
        list.on_key(key(KeyCode::Down), &clipboard);
        let scrolled = screen(&mut list, 60, 12);
        assert!(scrolled[0].starts_with("time"), "{scrolled:#?}");
        list.on_key(key(KeyCode::Char('k')), &clipboard);
        assert!(screen(&mut list, 60, 12)[0].starts_with("file"));
        list.on_key(key(KeyCode::Up), &clipboard);
        assert!(screen(&mut list, 60, 12)[0].starts_with("directory"));
    }

    #[test]
    fn a7_p_shows_the_full_directory() {
        let f = fixture(&[]);
        let clipboard = MemClipboard::new();
        let mut list = open(&f, &clipboard);
        list.on_key(key(KeyCode::Down), &clipboard);
        list.on_key(key(KeyCode::Char('p')), &clipboard);
        let lines = screen(&mut list, 80, 12);
        assert_eq!(lines[0].trim_end(), "directory  /w/api-server");
        assert_eq!(
            lines[1].trim_end(),
            "file       /w/api-server/notes/review-the-parser.txt"
        );
        assert_eq!(lines[3].trim_end(), "session    none");
        assert_eq!(lines[5].trim_end(), "review the parser");
        list.on_key(key(KeyCode::Char('p')), &clipboard);
        assert!(
            screen(&mut list, 80, 12)[0].contains("web-shop"),
            "p closes it"
        );
    }

    #[test]
    fn a7_control_characters_show_as_placeholders() {
        let odd = sample(
            "esc:\u{1b}[31m\tend\r\nbell\u{7}\u{7f}\u{85}\n",
            "/w/odd",
            "/w/odd/tab\tname.txt",
            datetime!(2026-12-05 16:25 UTC),
        );
        let f = fixture(&[odd]);
        let clipboard = MemClipboard::new();
        let mut list = open(&f, &clipboard);
        let lines = screen(&mut list, 80, 8);
        assert!(lines[0].contains("tab␉name.txt"), "{lines:#?}");

        list.on_key(key(KeyCode::Char('p')), &clipboard);
        let lines = screen(&mut list, 80, 12);
        // "esc:␛[31m" is 9 columns, so the tab runs to column 16.
        assert_eq!(lines[5].trim_end(), "esc:␛[31m       end␍", "{lines:#?}");
        assert_eq!(lines[6].trim_end(), "bell␇␡\u{FFFD}", "{lines:#?}");
    }

    #[test]
    fn a7_an_unparseable_record_is_skipped_and_counted() {
        let f = fixture(&[]);
        std::fs::write(
            f.records.join("20261205T000000.000000Z-1.json"),
            b"{ broken",
        )
        .unwrap();
        let mut list = open(&f, &MemClipboard::new());
        let lines = screen(&mut list, 80, 8);
        assert_eq!(list.entries.len(), 3);
        assert!(
            row_with(&lines, "could not be read").contains("1 record could not be read"),
            "{lines:#?}"
        );
    }

    #[test]
    fn a7_no_records_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = records::load(&dir.path().join("records")).unwrap();
        let mut list = List::new(loaded, clock(), &MemClipboard::new());
        let lines = screen(&mut list, 80, 6);
        assert!(lines[0].contains("No records yet"), "{lines:#?}");
        assert_eq!(
            list.on_key(key(KeyCode::Enter), &MemClipboard::new()),
            Action::Stay
        );
    }

    #[test]
    fn a7_q_and_ctrl_c_quit_and_nothing_else_does() {
        let f = fixture(&[]);
        let clipboard = MemClipboard::new();
        let mut list = open(&f, &clipboard);
        assert_eq!(
            list.on_key(key(KeyCode::Char('q')), &clipboard),
            Action::Quit
        );
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(list.on_key(ctrl_c, &clipboard), Action::Quit);
        for other in [
            key(KeyCode::Char('c')),
            key(KeyCode::Esc),
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        ] {
            assert_eq!(list.on_key(other, &clipboard), Action::Stay, "{other:?}");
        }
        assert_eq!(list.table.selected(), Some(0), "Ctrl-J is not j");
    }

    #[test]
    fn a7_the_mark_follows_the_clipboard_after_a_key() {
        let f = fixture(&[]);
        let clipboard = MemClipboard::new();
        let mut list = open(&f, &clipboard);
        assert!(!list.entries.iter().any(|entry| entry.marked));
        clipboard.write(b"an older one\n");
        list.on_key(key(KeyCode::Char('x')), &clipboard);
        let lines = screen(&mut list, 80, 8);
        assert!(row_with(&lines, "draft.txt").contains(MARK), "{lines:#?}");
    }

    #[test]
    fn times_today_and_otherwise() {
        let list = List::new(Loaded::default(), clock(), &MemClipboard::new());
        assert_eq!(list.short_time(datetime!(2026-12-05 00:05 UTC)), "00:05");
        assert_eq!(
            list.short_time(datetime!(2026-12-04 23:55 UTC)),
            "2026-12-04"
        );
        let shifted = List::new(
            Loaded::default(),
            Clock {
                now: NOW,
                to_local: |instant| instant.to_offset(time::macros::offset!(+9)),
            },
            &MemClipboard::new(),
        );
        // 16:30 UTC is 01:30 on the 6th at +9, so 23:55 UTC on the 5th is "today" there.
        assert_eq!(shifted.short_time(datetime!(2026-12-05 23:55 UTC)), "08:55");
    }

    /// A8: the observable end to end, on a named test pasteboard and temporary records.
    mod a8 {
        use objc2::msg_send;
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::NSString;

        use super::*;
        use crate::clipboard::MacPasteboard;
        use crate::copy::{self, Context};
        use crate::targets::{PasteboardTarget, TEST_PREFIX};

        /// Releases the test pasteboard even when an assertion fails.
        struct Released(String);

        impl Drop for Released {
            fn drop(&mut self) {
                let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(&self.0));
                // Not bound by objc2-app-kit 0.3.2.
                let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
            }
        }

        /// Reads the pasteboard with its own handle rather than qipi's.
        fn read(name: &str) -> Option<Vec<u8>> {
            NSPasteboard::pasteboardWithName(&NSString::from_str(name))
                .dataForType(unsafe { NSPasteboardTypeString })
                .map(|data| data.to_vec())
        }

        #[test]
        fn a8_recovery() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let name = format!("{TEST_PREFIX}a8-{}-{nanos}", std::process::id());
            let _released = Released(name.clone());
            let clipboard = MacPasteboard::new(&PasteboardTarget::Named(name.clone())).unwrap();

            let dir = tempfile::tempdir().unwrap();
            let records_dir = dir.path().join("records");
            let a = dir.path().join("a.txt");
            let b = dir.path().join("b.txt");
            let a_bytes = "prompt A: Cafe\u{301} \u{1F469}\u{200D}\u{1F4BB}\r\n".as_bytes();
            std::fs::write(&a, a_bytes).unwrap();
            std::fs::write(&b, b"prompt B\n").unwrap();

            for (file, at) in [
                (&a, datetime!(2026-12-05 15:40 UTC)),
                (&b, datetime!(2026-12-05 16:01 UTC)),
            ] {
                let context = Context {
                    cwd: dir.path().to_path_buf(),
                    session_id: None,
                    now: at,
                    pid: std::process::id(),
                };
                let report = copy::run(file.as_os_str(), &context, &clipboard, &records_dir);
                assert_eq!(report.code, 0, "{report:?}");
            }
            assert_eq!(
                read(&name).as_deref(),
                Some(&b"prompt B\n"[..]),
                "B overwrote A"
            );

            let loaded = records::load(&records_dir).unwrap();
            let mut list = List::new(loaded, clock(), &clipboard);
            list.on_key(key(KeyCode::Down), &clipboard);
            assert_eq!(list.selected().unwrap().file, a.to_string_lossy());
            list.on_key(key(KeyCode::Enter), &clipboard);

            assert_eq!(read(&name).as_deref(), Some(a_bytes));
            assert!(list.entries[1].marked && !list.entries[0].marked);
        }
    }

    /// PR5's measurement. Run it with `cargo test --release --bins -- --ignored`.
    #[test]
    #[ignore = "PR5 measurement: cargo test --release --bins -- --ignored --nocapture"]
    fn pr5_load_mark_and_draw_1000_records() {
        let dir = tempfile::tempdir().unwrap();
        let records_dir = dir.path().join("records");
        let base = datetime!(2026-12-01 09:00 UTC);
        let texts: Vec<String> = (0..1000)
            .map(|i| {
                let head = format!("draft {i:04}: ");
                let mut text = head.clone();
                while text.len() < 4095 {
                    text.push_str("lorem ipsum dolor sit amet ");
                }
                text.truncate(4095);
                text.push('\n');
                text
            })
            .collect();
        for (i, text) in texts.iter().enumerate() {
            let record = sample(
                text,
                &format!("/w/project-{}", i % 7),
                &format!("/w/project-{}/draft-{i:04}.txt", i % 7),
                base + Duration::seconds(i as i64 * 37),
            );
            records::write(&records_dir, &record, i as u32).unwrap();
        }
        assert!(texts.iter().all(|text| text.len() == 4096));
        let clipboard = MemClipboard::holding(texts[500].as_bytes());

        let mut runs = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let loaded = records::load(&records_dir).unwrap();
            let mut list = List::new(loaded, clock(), &clipboard);
            let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
            terminal.draw(|frame| list.draw(frame)).unwrap();
            runs.push(start.elapsed());
            assert_eq!(list.entries.len(), 1000);
            assert_eq!(list.entries.iter().filter(|entry| entry.marked).count(), 1);
        }
        let ms: Vec<String> = runs
            .iter()
            .map(|run| format!("{:.1}", run.as_secs_f64() * 1000.0))
            .collect();
        eprintln!(
            "PR5: load + mark + one draw, 1,000 records of 4,096 bytes: first run {} ms; \
             all five runs [{}] ms; predicted under 200 ms",
            ms[0],
            ms.join(", ")
        );
    }
}
