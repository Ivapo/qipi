//! The list: records newest first, the mark, Enter to put one back, the preview
//! (qp-001 §2.8). It is live: it runs the check of §2.11 every 500 ms and redraws when the
//! clipboard or the records changed.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::backend::Backend;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table, TableState};
use ratatui::{Frame, Terminal};
use time::{OffsetDateTime, UtcOffset};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::clipboard::Clipboard;
use crate::records::{self, Loaded, Named, Record};
use crate::watch::{self, Changes, Watch};

const MARK: &str = "● on clipboard";
const KEYS_LIST: &str = " enter copy again    ↑↓ jk move    p preview    q quit";
const KEYS_PREVIEW: &str = " enter copy again    ↑↓ jk scroll    p close    q quit";
const EMPTY: &str = " No records yet. `qipi copy <file>` makes one.";

/// The wall-clock time last taken, and how to turn an instant into local time. `main`
/// passes the system's local time; tests pass UTC. The time is taken again at each check,
/// so "today" moves past midnight.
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

/// The mark's rule (qp-001 §2.8): a record is on the clipboard when its text equals the
/// clipboard's plain-text data, byte for byte. `None`, no text, marks nothing. The list and
/// the stream (§2.12) both mark with this.
pub fn on_clipboard(text: &str, clipboard: Option<&[u8]>) -> bool {
    clipboard == Some(text.as_bytes())
}

struct Entry {
    /// The record's file name: its identity, which the selection follows.
    name: String,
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
    /// Why the last reload failed, until one succeeds.
    reload_error: Option<String>,
    clock: Clock,
    /// The clipboard's data as last read, `None` for no text. A reload marks against it.
    last: Option<Vec<u8>>,
    /// How many times the list was drawn, for the loop's tests.
    #[cfg(test)]
    draws: std::rc::Rc<std::cell::Cell<usize>>,
}

fn entries(records: Vec<Named>) -> Vec<Entry> {
    records
        .into_iter()
        .map(|Named { name, record }| Entry {
            name,
            record,
            marked: false,
        })
        .collect()
}

impl List {
    /// The selection starts on the newest record; the mark is computed at once against
    /// `clipboard`, the bytes the first check read (`None` for no text).
    pub fn new(loaded: Loaded, clock: Clock, clipboard: Option<&[u8]>) -> Self {
        let mut table = TableState::default();
        if !loaded.records.is_empty() {
            table.select(Some(0));
        }
        let mut list = List {
            entries: entries(loaded.records),
            skipped: loaded.skipped,
            table,
            preview: false,
            scroll: 0,
            view: (0, 0),
            status: None,
            reload_error: None,
            clock,
            last: None,
            #[cfg(test)]
            draws: Default::default(),
        };
        list.apply_mark(clipboard);
        list
    }

    /// Reads the clipboard and marks every record whose text equals its plain-text data,
    /// byte for byte. The bytes read become the bytes last read.
    pub fn refresh_mark(&mut self, clipboard: &dyn Clipboard) {
        let now = clipboard.read();
        self.apply_mark(now.as_deref());
    }

    /// Marks against given bytes, `None` meaning no text, and keeps them as the bytes last
    /// read. True when any row's mark changed.
    pub fn apply_mark(&mut self, bytes: Option<&[u8]>) -> bool {
        self.last = bytes.map(<[u8]>::to_vec);
        self.mark()
    }

    fn mark(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            let marked = on_clipboard(&entry.record.text, self.last.as_deref());
            changed |= marked != entry.marked;
            entry.marked = marked;
        }
        changed
    }

    /// Replaces the rows with a fresh load, marked against the bytes last read. The
    /// selection stays on its record wherever it now sits, and an open preview stays on it
    /// at the same scroll. If the record is gone, the selection takes the row now at its
    /// position, or the last row, and the preview starts from the top; with no rows left
    /// it closes. A list that had no rows selects the newest. A failed reload keeps the
    /// rows and says so in the status line until one succeeds. True when there is
    /// something new to draw: other names, another order or another count of skipped
    /// files, or the failure message appearing, changing or going.
    pub fn reload(&mut self, loaded: io::Result<Loaded>) -> bool {
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                let message = format!(" the records could not be reloaded: {error}");
                let changed = self.reload_error.as_deref() != Some(message.as_str());
                self.reload_error = Some(message);
                return changed;
            }
        };
        let cleared = self.reload_error.take().is_some();
        let same = loaded.skipped == self.skipped
            && loaded.records.len() == self.entries.len()
            && loaded
                .records
                .iter()
                .zip(&self.entries)
                .all(|(new, old)| new.name == old.name);
        let selected_name = self
            .table
            .selected()
            .and_then(|i| self.entries.get(i))
            .map(|entry| entry.name.clone());
        let selected_index = self.table.selected();

        self.entries = entries(loaded.records);
        self.skipped = loaded.skipped;
        self.mark();

        if self.entries.is_empty() {
            self.table.select(None);
            self.preview = false;
            self.scroll = 0;
        } else if let (Some(name), Some(index)) = (selected_name, selected_index) {
            match self.entries.iter().position(|entry| entry.name == name) {
                Some(position) => self.table.select(Some(position)),
                None => {
                    self.table.select(Some(index.min(self.entries.len() - 1)));
                    self.scroll = 0;
                }
            }
        } else {
            self.table.select(Some(0));
        }
        !same || cleared
    }

    /// Takes the wall-clock time again. True when the local date changed, which changes
    /// which rows show a time and which a date.
    pub fn set_now(&mut self, now: OffsetDateTime) -> bool {
        let to_local = self.clock.to_local;
        let before = to_local(self.clock.now).date();
        self.clock.now = now;
        to_local(now).date() != before
    }

    /// Applies one check's findings (§2.11): the date, then the clipboard, then the
    /// records, which `reload` loads only when the directory's state changed. The first
    /// read after the count moved always draws; a second read draws only when the mark it
    /// computes differs. True when the list must be drawn.
    pub fn apply(
        &mut self,
        changes: &Changes,
        reload: impl FnOnce() -> io::Result<Loaded>,
        now: OffsetDateTime,
    ) -> bool {
        let mut draw = self.set_now(now);
        if changes.clipboard.was_read() {
            let changed = self.apply_mark(changes.clipboard.bytes());
            draw |= changed || !changes.second_read;
        }
        if changes.records {
            draw |= self.reload(reload());
        }
        draw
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
        #[cfg(test)]
        self.draws.set(self.draws.get() + 1);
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
        if let Some(message) = &self.reload_error {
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

/// Where the loop's events come from: the terminal in `main`, a script in tests.
pub trait Events {
    /// True when an event is ready, waiting at most `timeout`.
    fn poll(&self, timeout: Duration) -> io::Result<bool>;
    fn read(&self) -> io::Result<Event>;
}

/// The loop's two clocks: a monotonic one times the period, so a wall-clock step cannot
/// stretch it, and the wall clock says what "today" is.
pub trait Clocks {
    fn monotonic(&self) -> Instant;
    fn wall(&self) -> OffsetDateTime;
}

/// crossterm's events from the terminal.
pub struct TerminalEvents;

impl Events for TerminalEvents {
    fn poll(&self, timeout: Duration) -> io::Result<bool> {
        event::poll(timeout)
    }

    fn read(&self) -> io::Result<Event> {
        event::read()
    }
}

/// The system's clocks.
pub struct SystemClocks;

impl Clocks for SystemClocks {
    fn monotonic(&self) -> Instant {
        Instant::now()
    }

    fn wall(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

/// Draws, then waits for an event for at most the time left until the next check, and
/// runs the check when it falls due, 500 ms after the last one whatever arrived in
/// between. It draws after every event, and after a check only when the check changed
/// something. Returns on q or Ctrl-C. The terminal is set up and restored by the caller,
/// which also ran the first check, just before building the list.
pub fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    list: &mut List,
    clipboard: &dyn Clipboard,
    watch: &mut Watch,
    records_dir: &Path,
    events: &dyn Events,
    clocks: &dyn Clocks,
) -> io::Result<()>
where
    B::Error: Send + Sync + 'static,
{
    let mut draw = |list: &mut List| {
        terminal
            .draw(|frame| list.draw(frame))
            .map(|_| ())
            .map_err(io::Error::other)
    };
    let mut due = clocks.monotonic() + watch::PERIOD;
    draw(list)?;
    loop {
        let now = clocks.monotonic();
        if now < due && events.poll(due - now)? {
            if let Event::Key(key) = events.read()?
                && list.on_key(key, clipboard) == Action::Quit
            {
                return Ok(());
            }
            draw(list)?;
        }
        let now = clocks.monotonic();
        if now >= due {
            due = now + watch::PERIOD;
            let changes = watch.check(clipboard);
            if list.apply(&changes, || records::load(records_dir), clocks.wall()) {
                draw(list)?;
            }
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
        let bytes = clipboard.read();
        List::new(
            records::load(&fixture.records).unwrap(),
            clock(),
            bytes.as_deref(),
        )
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
        let mut list = List::new(loaded, clock(), None);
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
        let list = List::new(Loaded::default(), clock(), None);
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
            None,
        );
        // 16:30 UTC is 01:30 on the 6th at +9, so 23:55 UTC on the 5th is "today" there.
        assert_eq!(shifted.short_time(datetime!(2026-12-05 23:55 UTC)), "08:55");
    }

    /// A9 and A10: the live list (§2.11), on `MemClipboard` and temporary records.
    mod live {
        use std::cell::{Cell as StdCell, RefCell};
        use std::collections::VecDeque;
        use std::rc::Rc;
        use std::time::Duration;

        use ratatui::crossterm::event::Event;

        use super::*;
        use crate::watch::Watch;

        /// A list opened as `main` opens it: the check's first call gives the opening load
        /// and mark.
        struct Live {
            fixture: Fixture,
            clipboard: MemClipboard,
            watch: Watch,
            list: List,
        }

        impl Live {
            fn open(fixture: Fixture, clipboard: MemClipboard) -> Self {
                let mut watch = Watch::new(&fixture.records);
                let first = watch.check(&clipboard);
                assert!(first.records);
                let loaded = records::load(&fixture.records).unwrap();
                let list = List::new(loaded, clock(), first.clipboard.bytes());
                Live {
                    fixture,
                    clipboard,
                    watch,
                    list,
                }
            }

            /// One check at `now`; true when the list must be drawn.
            fn tick_at(&mut self, now: OffsetDateTime) -> bool {
                let changes = self.watch.check(&self.clipboard);
                let dir = self.fixture.records.clone();
                self.list.apply(&changes, || records::load(&dir), now)
            }

            fn tick(&mut self) -> bool {
                self.tick_at(NOW)
            }

            fn marked(&self) -> Vec<&str> {
                self.list
                    .entries
                    .iter()
                    .filter(|entry| entry.marked)
                    .map(|entry| file_name(&entry.record.file))
                    .collect()
            }

            fn write(&self, text: &str, file: &str, at: OffsetDateTime, pid: u32) {
                let record = sample(text, "/w/new", &format!("/w/new/{file}"), at);
                records::write(&self.fixture.records, &record, pid).unwrap();
            }

            fn selected_file(&self) -> &str {
                file_name(&self.list.selected().unwrap().file)
            }
        }

        #[test]
        fn a9_another_programs_bytes_move_the_mark() {
            let twin = sample(
                "review the parser\n",
                "/w/tools",
                "/w/tools/twin.txt",
                datetime!(2026-12-05 12:00 UTC),
            );
            let mut live = Live::open(fixture(&[twin]), MemClipboard::new());
            assert!(live.marked().is_empty());
            assert!(!live.tick(), "nothing changed");

            live.clipboard.copied_by_other(b"review the parser\n");
            assert!(live.tick());
            assert_eq!(live.marked(), ["review-the-parser.txt", "twin.txt"]);

            live.clipboard
                .copied_by_other(b"something no record holds\n");
            assert!(live.tick());
            assert!(live.marked().is_empty());
        }

        #[test]
        fn a9_nothing_changed_reads_and_loads_nothing() {
            let mut live = Live::open(fixture(&[]), MemClipboard::holding(b"next step\n"));
            let reads = live.clipboard.data_reads();
            for _ in 0..5 {
                let changes = live.watch.check(&live.clipboard);
                let mut loads = 0;
                let draw = live.list.apply(
                    &changes,
                    || {
                        loads += 1;
                        Ok(Loaded::default())
                    },
                    NOW,
                );
                assert!(!draw);
                assert_eq!(loads, 0, "no record is loaded");
            }
            assert_eq!(live.clipboard.data_reads(), reads);
        }

        #[test]
        fn a9_cleared_then_set_without_a_rise_the_mark_follows() {
            let mut live = Live::open(fixture(&[]), MemClipboard::holding(b"next step\n"));
            assert_eq!(live.marked(), ["next-step.txt"]);
            live.clipboard.clear();
            assert!(live.tick());
            assert!(live.marked().is_empty());
            live.clipboard.set_without_raise(b"an older one\n");
            assert!(live.tick(), "the second read moves the mark");
            assert_eq!(live.marked(), ["draft.txt"]);
            let reads = live.clipboard.data_reads();
            assert!(!live.tick());
            assert_eq!(live.clipboard.data_reads(), reads, "then nothing is read");
        }

        #[test]
        fn a9_cleared_and_left_without_text_the_mark_leaves() {
            let mut live = Live::open(fixture(&[]), MemClipboard::holding(b"next step\n"));
            assert_eq!(live.marked(), ["next-step.txt"]);
            live.clipboard.clear();
            assert!(live.tick());
            assert!(live.marked().is_empty(), "the mark leaves every row");
            let reads = live.clipboard.data_reads();
            for _ in 0..5 {
                assert!(!live.tick(), "the second read draws nothing");
            }
            assert_eq!(live.clipboard.data_reads(), reads + 1);
        }

        #[test]
        fn a9_a_new_record_is_the_top_row_and_marked_without_a_read() {
            let mut live = Live::open(fixture(&[]), MemClipboard::holding(b"fresh\n"));
            assert!(live.marked().is_empty());
            let reads = live.clipboard.data_reads();
            live.write("fresh\n", "fresh.txt", datetime!(2026-12-05 16:10 UTC), 90);
            assert!(live.tick());
            assert_eq!(live.clipboard.data_reads(), reads, "no data read for it");
            assert_eq!(file_name(&live.list.entries[0].record.file), "fresh.txt");
            assert_eq!(live.marked(), ["fresh.txt"]);
            let lines = screen(&mut live.list, 80, 8);
            assert!(
                lines[0].contains("fresh.txt") && lines[0].contains(MARK),
                "{lines:#?}"
            );
        }

        #[test]
        fn a9_the_selection_and_the_preview_follow_their_record() {
            let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
            let third = sample(
                &long,
                "/w/long",
                "/w/long/long.txt",
                datetime!(2026-12-05 15:30 UTC),
            );
            let mut live = Live::open(fixture(&[third]), MemClipboard::new());
            let clipboard = MemClipboard::new();
            live.list.on_key(key(KeyCode::Down), &clipboard);
            live.list.on_key(key(KeyCode::Down), &clipboard);
            assert_eq!(live.list.table.selected(), Some(2));
            assert_eq!(live.selected_file(), "long.txt");

            live.list.on_key(key(KeyCode::Char('p')), &clipboard);
            screen(&mut live.list, 60, 12);
            for _ in 0..3 {
                live.list.on_key(key(KeyCode::Char('j')), &clipboard);
            }
            let before = screen(&mut live.list, 60, 12);
            assert!(before[0].starts_with("session"), "{before:#?}");

            live.write("one\n", "one.txt", datetime!(2026-12-05 16:10 UTC), 91);
            live.write("two\n", "two.txt", datetime!(2026-12-05 16:11 UTC), 92);
            assert!(live.tick());
            assert_eq!(live.list.table.selected(), Some(4), "now the fifth row");
            assert_eq!(live.selected_file(), "long.txt");
            assert!(live.list.preview);
            assert_eq!(live.list.scroll, 3);
            assert_eq!(screen(&mut live.list, 60, 12), before);
        }

        #[test]
        fn a9_a_removed_record_gives_its_place_to_the_next() {
            let mut live = Live::open(fixture(&[]), MemClipboard::new());
            let clipboard = MemClipboard::new();
            live.list.on_key(key(KeyCode::Down), &clipboard);
            assert_eq!(live.selected_file(), "review-the-parser.txt");
            let name = live.list.entries[1].name.clone();
            std::fs::remove_file(live.fixture.records.join(name)).unwrap();
            assert!(live.tick());
            assert_eq!(live.list.entries.len(), 2);
            assert_eq!(live.list.table.selected(), Some(1));
            assert_eq!(
                live.selected_file(),
                "draft.txt",
                "the row now at its position"
            );

            // On the last row, with the preview open and scrolled: the last row, from
            // its top.
            live.list.on_key(key(KeyCode::Char('p')), &clipboard);
            screen(&mut live.list, 60, 4);
            live.list.on_key(key(KeyCode::Down), &clipboard);
            assert!(live.list.scroll > 0);
            let name = live.list.entries[1].name.clone();
            std::fs::remove_file(live.fixture.records.join(name)).unwrap();
            assert!(live.tick());
            assert_eq!(live.list.table.selected(), Some(0));
            assert_eq!(live.selected_file(), "next-step.txt");
            assert!(live.list.preview);
            assert_eq!(live.list.scroll, 0);

            // No rows left: the preview closes.
            let name = live.list.entries[0].name.clone();
            std::fs::remove_file(live.fixture.records.join(name)).unwrap();
            assert!(live.tick());
            assert!(live.list.entries.is_empty() && !live.list.preview);
            assert_eq!(live.list.table.selected(), None);
            assert!(screen(&mut live.list, 80, 6)[0].contains("No records yet"));
        }

        #[test]
        fn a9_only_a_temporary_file_draws_nothing() {
            let mut live = Live::open(fixture(&[]), MemClipboard::new());
            std::fs::write(live.fixture.records.join(".tmp-half.json"), b"{").unwrap();
            assert!(!live.tick());
            assert_eq!(live.list.entries.len(), 3);
        }

        #[test]
        fn a9_a_directory_absent_at_opening_then_created() {
            let dir = tempfile::tempdir().unwrap();
            let fixture = Fixture {
                records: dir.path().join("records"),
                _dir: dir,
            };
            let mut live = Live::open(fixture, MemClipboard::new());
            assert!(live.list.entries.is_empty());
            assert!(!live.tick());
            live.write("first\n", "first.txt", datetime!(2026-12-05 16:10 UTC), 93);
            assert!(live.tick());
            assert_eq!(live.list.entries.len(), 1);
            assert_eq!(live.list.table.selected(), Some(0));
            assert!(screen(&mut live.list, 80, 6)[0].starts_with(" > "));
        }

        #[test]
        fn a9_a_failed_reload_keeps_the_rows_until_one_succeeds() {
            let mut live = Live::open(fixture(&[]), MemClipboard::new());
            let records = live.fixture.records.clone();
            let aside = records.with_file_name("records-aside");
            std::fs::rename(&records, &aside).unwrap();
            std::fs::write(&records, b"not a directory").unwrap();
            assert!(live.tick());
            assert_eq!(live.list.entries.len(), 3, "the rows stay");
            let lines = screen(&mut live.list, 120, 8);
            assert!(
                row_with(&lines, "could not be reloaded").starts_with(" the records"),
                "{lines:#?}"
            );

            std::fs::remove_file(&records).unwrap();
            std::fs::rename(&aside, &records).unwrap();
            live.write("back\n", "back.txt", datetime!(2026-12-05 16:10 UTC), 94);
            assert!(live.tick());
            assert_eq!(live.list.entries.len(), 4);
            assert_eq!(file_name(&live.list.entries[0].record.file), "back.txt");
            let lines = screen(&mut live.list, 120, 8);
            assert!(
                !lines
                    .iter()
                    .any(|line| line.contains("could not be reloaded")),
                "{lines:#?}"
            );
        }

        #[test]
        fn a9_past_midnight_yesterdays_rows_show_their_date() {
            let mut live = Live::open(fixture(&[]), MemClipboard::new());
            assert!(row_with(&screen(&mut live.list, 80, 8), "next-step.txt").contains("16:01"));
            assert!(!live.tick_at(datetime!(2026-12-05 23:59 UTC)), "same day");
            assert!(
                live.tick_at(datetime!(2026-12-06 00:01 UTC)),
                "past midnight"
            );
            let lines = screen(&mut live.list, 80, 8);
            assert!(
                row_with(&lines, "next-step.txt").contains("2026-12-05"),
                "{lines:#?}"
            );
        }

        /// What the script does at a given scripted time.
        enum Step<'a> {
            Event(Event),
            Do(Box<dyn Fn() + 'a>),
        }

        /// A scripted event source and pair of clocks sharing one scripted time. `poll`
        /// advances the time to the next event, or by its timeout, running any action due
        /// on the way.
        struct Script<'a> {
            start: Instant,
            elapsed: StdCell<Duration>,
            wall_shift: Rc<StdCell<time::Duration>>,
            steps: RefCell<VecDeque<(Duration, Step<'a>)>>,
        }

        impl<'a> Script<'a> {
            fn new(
                mut steps: Vec<(Duration, Step<'a>)>,
                wall_shift: Rc<StdCell<time::Duration>>,
            ) -> Self {
                steps.sort_by_key(|(at, _)| *at);
                Script {
                    start: Instant::now(),
                    elapsed: StdCell::new(Duration::ZERO),
                    wall_shift,
                    steps: RefCell::new(steps.into()),
                }
            }
        }

        impl Events for Script<'_> {
            fn poll(&self, timeout: Duration) -> io::Result<bool> {
                let deadline = self.elapsed.get() + timeout;
                assert!(deadline < Duration::from_secs(600), "the script ran away");
                loop {
                    let next = self
                        .steps
                        .borrow()
                        .front()
                        .map(|(at, step)| (*at, matches!(step, Step::Event(_))));
                    match next {
                        Some((at, is_event)) if at <= deadline => {
                            self.elapsed.set(self.elapsed.get().max(at));
                            if is_event {
                                return Ok(true);
                            }
                            let step = self.steps.borrow_mut().pop_front();
                            if let Some((_, Step::Do(action))) = step {
                                action();
                            }
                        }
                        _ => {
                            self.elapsed.set(deadline);
                            return Ok(false);
                        }
                    }
                }
            }

            fn read(&self) -> io::Result<Event> {
                match self.steps.borrow_mut().pop_front() {
                    Some((_, Step::Event(event))) => Ok(event),
                    _ => panic!("read with no event ready"),
                }
            }
        }

        impl Clocks for Script<'_> {
            fn monotonic(&self) -> Instant {
                self.start + self.elapsed.get()
            }

            fn wall(&self) -> OffsetDateTime {
                NOW + self.elapsed.get() + self.wall_shift.get()
            }
        }

        #[test]
        fn a10_the_loop_draws_after_events_and_changes_only() {
            let f = fixture(&[]);
            let clipboard = MemClipboard::new();
            let mut watch = Watch::new(&f.records);
            let first = watch.check(&clipboard);
            let mut list = List::new(
                records::load(&f.records).unwrap(),
                clock(),
                first.clipboard.bytes(),
            );
            let draws = list.draws.clone();
            let seen: RefCell<Vec<(&str, usize, usize)>> = RefCell::default();
            let ms = Duration::from_millis;
            let note = |label: &'static str| {
                let draws = draws.clone();
                let clipboard = &clipboard;
                let seen = &seen;
                Step::Do(Box::new(move || {
                    seen.borrow_mut()
                        .push((label, draws.get(), clipboard.count_reads()));
                }))
            };
            let x = || Step::Event(Event::Key(key(KeyCode::Char('x'))));
            let wall_shift: Rc<StdCell<time::Duration>> = Rc::default();
            let shift = wall_shift.clone();
            let records_dir = f.records.clone();

            let mut steps = vec![
                (ms(100), note("opened")),
                (ms(10_200), note("idle")),
                (
                    ms(10_250),
                    Step::Do(Box::new(|| clipboard.copied_by_other(b"an older one\n"))),
                ),
                (ms(10_750), note("count")),
                (
                    ms(11_000),
                    Step::Do(Box::new(move || {
                        let record = sample(
                            "new\n",
                            "/w/new",
                            "/w/new/new.txt",
                            datetime!(2026-12-05 16:20 UTC),
                        );
                        records::write(&records_dir, &record, 77).unwrap();
                    })),
                ),
                (ms(11_750), note("record")),
                (ms(12_000), x()),
                (ms(12_100), note("key")),
                (ms(12_200), Step::Event(Event::Resize(80, 8))),
                (ms(12_300), note("resize")),
                (ms(12_900), note("keys from")),
                (ms(15_050), note("keys to")),
                (
                    ms(16_250),
                    Step::Do(Box::new(move || shift.set(-time::Duration::HOUR))),
                ),
                (ms(16_300), note("stepped back")),
                (ms(16_600), note("after step")),
                (ms(17_000), Step::Event(Event::Key(key(KeyCode::Char('q'))))),
            ];
            for i in 0..=20 {
                steps.push((ms(13_000 + i * 100), x()));
            }
            let script = Script::new(steps, wall_shift);

            let mut terminal = Terminal::new(TestBackend::new(80, 8)).unwrap();
            run(
                &mut terminal,
                &mut list,
                &clipboard,
                &mut watch,
                &f.records,
                &script,
                &script,
            )
            .unwrap();
            drop(script);

            let seen = seen.into_inner();
            let at = |label: &str| {
                *seen
                    .iter()
                    .find(|(l, _, _)| *l == label)
                    .unwrap_or_else(|| panic!("{label}: {seen:?}"))
            };
            let (_, opened, reads_at_open) = at("opened");
            assert_eq!(opened, 1, "one draw at opening");
            assert_eq!(reads_at_open, 1, "the opening check only");
            let (_, idle, reads) = at("idle");
            assert_eq!(idle, 1, "twenty idle periods add no draw");
            assert_eq!(reads - reads_at_open, 20, "twenty checks ran");
            assert_eq!(at("count").1, 2, "a raised count adds one");
            assert_eq!(at("record").1, 3, "a new record adds one");
            assert_eq!(at("key").1, 4, "a key adds one");
            assert_eq!(at("resize").1, 5, "a resize adds one");
            let (_, from_draws, from_reads) = at("keys from");
            let (_, to_draws, to_reads) = at("keys to");
            assert_eq!(to_draws - from_draws, 21, "each key draws");
            assert_eq!(to_reads - from_reads, 5, "keys do not postpone the check");
            let (_, _, before_step) = at("stepped back");
            let (_, _, after_step) = at("after step");
            assert_eq!(
                after_step - before_step,
                1,
                "a wall clock stepped back does not delay it"
            );
            assert!(list.entries[0].record.file.ends_with("new.txt"));
        }
    }

    /// PR8's measurement. Run it with `cargo test --release --bins -- --ignored`.
    #[test]
    #[ignore = "PR8 measurement: cargo test --release --bins -- --ignored --nocapture"]
    fn pr8_a_thousand_records_of_16_kb_per_copy() {
        use crate::watch::Watch;

        let dir = tempfile::tempdir().unwrap();
        let records_dir = dir.path().join("records");
        let base = datetime!(2026-12-01 09:00 UTC);
        let text = |i: usize| {
            let mut text = format!("draft {i:04}: ");
            while text.len() < 16_383 {
                text.push_str("lorem ipsum dolor sit amet ");
            }
            text.truncate(16_383);
            text.push('\n');
            text
        };
        for i in 0..1000 {
            let record = sample(
                &text(i),
                &format!("/w/project-{}", i % 7),
                &format!("/w/project-{}/draft-{i:04}.txt", i % 7),
                base + Duration::seconds(i as i64 * 37),
            );
            records::write(&records_dir, &record, i as u32).unwrap();
        }
        assert_eq!(text(0).len(), 16_384);

        let clipboard = MemClipboard::holding(text(500).as_bytes());
        let mut watch = Watch::new(&records_dir);
        let first = watch.check(&clipboard);
        let mut list = List::new(
            records::load(&records_dir).unwrap(),
            clock(),
            first.clipboard.bytes(),
        );
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| list.draw(frame)).unwrap();

        let ms = |d: std::time::Duration| format!("{:.2}", d.as_secs_f64() * 1000.0);
        let mut reloads = Vec::new();
        let mut marks = Vec::new();
        for run in 0..5 {
            let i = 1000 + run;
            let record = sample(
                &text(i),
                "/w/project-new",
                &format!("/w/project-new/draft-{i:04}.txt"),
                base + Duration::days(30) + Duration::seconds(run as i64),
            );
            records::write(&records_dir, &record, i as u32).unwrap();
            let start = Instant::now();
            let changes = watch.check(&clipboard);
            assert!(changes.records);
            assert!(list.apply(&changes, || records::load(&records_dir), NOW));
            terminal.draw(|frame| list.draw(frame)).unwrap();
            reloads.push(start.elapsed());
            assert_eq!(list.entries.len(), i + 1);

            clipboard.copied_by_other(text(run * 100).as_bytes());
            let start = Instant::now();
            let changes = watch.check(&clipboard);
            assert!(!changes.records);
            assert!(list.apply(&changes, || unreachable!(), NOW));
            terminal.draw(|frame| list.draw(frame)).unwrap();
            marks.push(start.elapsed());
            assert_eq!(list.entries.iter().filter(|entry| entry.marked).count(), 1);
        }
        let all = |runs: &[std::time::Duration]| {
            runs.iter()
                .map(|run| ms(*run))
                .collect::<Vec<_>>()
                .join(", ")
        };
        eprintln!(
            "PR8: 1,000 records of 16,384 bytes. Reload after one new record, with the mark \
             and one draw: [{}] ms, predicted under 150 ms. Clipboard change alone, the \
             mark and one draw: [{}] ms, predicted under 5 ms",
            all(&reloads),
            all(&marks)
        );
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
            let mut list = List::new(loaded, clock(), clipboard.read().as_deref());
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
            let mut list = List::new(loaded, clock(), clipboard.read().as_deref());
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
