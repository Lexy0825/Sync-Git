use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use crossterm::cursor::{Hide, MoveUp, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::style::{Attribute, Color, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{self, Clear, ClearType};

use crate::{Error, Result};

const VISIBLE_SELECT: usize = 10;
const VISIBLE_FOLDERS: usize = 12;

/// Terminal UI state: colors, quiet mode, JSON mode.
#[derive(Clone, Copy)]
pub struct Ui {
    pub color: bool,
    pub quiet: bool,
    pub json: bool,
}

impl Ui {
    pub fn from_flags(json: bool, quiet: bool) -> Ui {
        let no_color = std::env::var_os("NO_COLOR")
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let color = io::stdout().is_terminal() && !no_color && !quiet && !json;
        Ui { color, quiet, json }
    }

    /// True only with a real terminal on stdin and stdout. Without TTY gsync never prompts.
    pub fn prompts_enabled(&self) -> bool {
        io::stdin().is_terminal() && io::stdout().is_terminal()
    }

    /// True when interactive questions are allowed (TTY and not JSON mode).
    pub fn can_prompt(&self) -> bool {
        self.prompts_enabled() && !self.json
    }

    fn paint(&self, color: Color, bold: bool, text: &str) -> String {
        if !self.color {
            return text.to_string();
        }
        let mut out = String::new();
        out.push_str(&SetForegroundColor(color).to_string());
        if bold {
            out.push_str(&SetAttribute(Attribute::Bold).to_string());
        }
        out.push_str(text);
        out.push_str(&ResetColor.to_string());
        out
    }

    pub fn cyan(&self, t: &str) -> String {
        self.paint(Color::Cyan, false, t)
    }
    pub fn cyan_bold(&self, t: &str) -> String {
        self.paint(Color::Cyan, true, t)
    }
    pub fn green(&self, t: &str) -> String {
        self.paint(Color::Green, false, t)
    }
    pub fn yellow(&self, t: &str) -> String {
        self.paint(Color::Yellow, false, t)
    }
    pub fn red(&self, t: &str) -> String {
        self.paint(Color::Red, false, t)
    }
    pub fn gray(&self, t: &str) -> String {
        self.paint(Color::DarkGrey, false, t)
    }

    pub fn header(&self) {
        if self.quiet || self.json {
            return;
        }
        println!(
            "{} {}",
            self.cyan_bold("◆ gsync"),
            self.gray(&format!("v{}", env!("CARGO_PKG_VERSION")))
        );
        println!(
            "  {}",
            self.gray("Safe snapshot sync for local Git repositories")
        );
        println!();
    }

    pub fn blank(&self) {
        if !self.quiet && !self.json {
            println!();
        }
    }

    pub fn ok(&self, msg: &str) {
        if !self.quiet && !self.json {
            println!("  {} {}", self.green("✔"), msg);
        }
    }

    pub fn warn(&self, msg: &str) {
        if !self.quiet && !self.json {
            println!("  {} {}", self.yellow("!"), msg);
        }
    }

    pub fn info(&self, msg: &str) {
        if !self.quiet && !self.json {
            println!("  {} {}", self.cyan("›"), msg);
        }
    }

    pub fn detail(&self, msg: &str) {
        if !self.quiet && !self.json {
            println!("    {}", self.gray(msg));
        }
    }

    pub fn emit_json(&self, value: &serde_json::Value) {
        if self.json {
            let text = serde_json::to_string_pretty(value)
                .unwrap_or_else(|_| "{}".to_string());
            println!("{}", text);
        }
    }

    /// Print an error block: first line with ✖, following lines indented. Silent in quiet/JSON mode.
    pub fn fail(&self, msg: &str) {
        if self.quiet || self.json {
            return;
        }
        let mut lines = msg.lines();
        if let Some(first) = lines.next() {
            eprintln!("  {} {}", self.red("✖"), first);
        }
        for line in lines {
            eprintln!("    {}", line);
        }
    }

    /// Show a small spinner with `label` while `op` runs.
    /// Without colors, quiet, or JSON it just runs `op`.
    pub fn with_spinner<T>(&self, label: &str, op: impl FnOnce() -> T) -> T {
        if !self.color || self.quiet || self.json {
            return op();
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = stop.clone();
        let label_owned = label.to_string();
        let handle = std::thread::spawn(move || {
            let frames = ['|', '/', '-', '\\'];
            let mut i = 0usize;
            while !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
                print!("\r  {} {}", frames[i % frames.len()], label_owned);
                let _ = io::stdout().flush();
                i += 1;
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
            print!("\r{}\r", " ".repeat(label_owned.chars().count() + 6));
            let _ = io::stdout().flush();
        });
        let result = op();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = handle.join();
        result
    }

    /// Box-drawing table with double lines (╔═╦╗ ║ ╠╬╣ ╚╩╝). Optional header row.
    /// First column in cyan, header in cyan bold, borders in gray.
    pub fn box_table(&self, headers: Option<&[&str]>, rows: &[Vec<String>]) {
        self.box_table_ex(headers, rows, false);
    }

    /// Same table as `box_table`, but a ╠═╬═╣ rule separates each data row.
    pub fn box_table_rows_separated(&self, headers: Option<&[&str]>, rows: &[Vec<String>]) {
        self.box_table_ex(headers, rows, true);
    }

    fn box_table_ex(
        &self,
        headers: Option<&[&str]>,
        rows: &[Vec<String>],
        separate_rows: bool,
    ) {
        if self.quiet || self.json {
            return;
        }
        let cols = headers
            .map(|h| h.len())
            .unwrap_or_else(|| rows.iter().map(|r| r.len()).max().unwrap_or(0));
        if cols == 0 {
            return;
        }
        let mut widths = vec![0usize; cols];
        if let Some(h) = headers {
            for (i, c) in h.iter().enumerate() {
                widths[i] = widths[i].max(visible_len(c));
            }
        }
        for row in rows {
            for (i, cell) in row.iter().enumerate().take(cols) {
                widths[i] = widths[i].max(visible_len(cell));
            }
        }
        let rule = |left: &str, mid: &str, right: &str| {
            let inner = widths
                .iter()
                .map(|w| "═".repeat(w + 2))
                .collect::<Vec<_>>()
                .join(mid);
            self.gray(&format!("  {}{}{}", left, inner, right))
        };
        println!("{}", rule("╔", "╦", "╗"));
        if let Some(h) = headers {
            let mut line = String::new();
            line.push_str(&self.gray("  ║"));
            for i in 0..cols {
                let raw = h.get(i).copied().unwrap_or("");
                line.push(' ');
                line.push_str(&self.cyan_bold(&pad(raw, widths[i])));
                line.push(' ');
                line.push_str(&self.gray("║"));
            }
            println!("{}", line);
            println!("{}", rule("╠", "╬", "╣"));
        }
        for (r, row) in rows.iter().enumerate() {
            if separate_rows && r > 0 {
                println!("{}", rule("╠", "╬", "╣"));
            }
            let mut line = String::new();
            line.push_str(&self.gray("  ║"));
            for i in 0..cols {
                let raw = row.get(i).cloned().unwrap_or_default();
                line.push(' ');
                if i == 0 {
                    line.push_str(&self.cyan(&pad(&raw, widths[i])));
                } else {
                    line.push_str(&pad(&raw, widths[i]));
                }
                line.push(' ');
                line.push_str(&self.gray("║"));
            }
            println!("{}", line);
        }
        println!("{}", rule("╚", "╩", "╝"));
    }

    /// Editable two-column box table (same double-line characters as box_table).
    /// First column is the field label, second column is the value edited with the keyboard.
    /// Tab/Down: next field, Shift+Tab/Up: previous field, Enter: confirm, Esc: cancel.
    /// Returns the edited values, or None when cancelled.
    pub fn edit_form(&self, labels: &[&str], initial: &[String]) -> Result<Option<Vec<String>>> {
        if labels.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let _guard = RawGuard::enter()?;
        let mut values: Vec<String> = (0..labels.len())
            .map(|i| initial.get(i).cloned().unwrap_or_default())
            .collect();
        let mut active = 0usize;
        let mut drawn = 0usize;

        loop {
            let label_w = labels.iter().map(|l| visible_len(l)).max().unwrap_or(0);
            let value_w = values
                .iter()
                .map(|v| visible_len(v) + 1)
                .max()
                .unwrap_or(0)
                .max(45);
            let rule = |left: &str, mid: &str, right: &str| {
                self.gray(&format!(
                    "  {}{}{}{}{}",
                    left,
                    "═".repeat(label_w + 2),
                    mid,
                    "═".repeat(value_w + 2),
                    right
                ))
            };
            let border = self.gray("║");

            let mut lines: Vec<String> = Vec::new();
            lines.push(rule("╔", "╦", "╗"));
            for (i, label) in labels.iter().enumerate() {
                if i > 0 {
                    lines.push(rule("╠", "╬", "╣"));
                }
                let label_text = if i == active {
                    self.cyan_bold(&pad(label, label_w))
                } else {
                    self.cyan(&pad(label, label_w))
                };
                let shown = if i == active {
                    format!("{}▌", values[i])
                } else {
                    values[i].clone()
                };
                let value_text = if i == active {
                    self.cyan_bold(&pad(&shown, value_w))
                } else {
                    pad(&shown, value_w)
                };
                lines.push(format!(
                    "  {} {} {} {} {}",
                    border, label_text, border, value_text, border
                ));
            }
            lines.push(rule("╚", "╩", "╝"));
            lines.push(String::new());
            lines.push(format!(
                "  {}",
                self.gray("Tab/Up/Down move  type to edit  Backspace delete  Enter confirm  Esc cancel")
            ));
            redraw(&mut drawn, &lines)?;

            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if is_ctrl_c(&k) {
                        clear_block(drawn)?;
                        return Ok(None);
                    }
                    match k.code {
                        KeyCode::Tab | KeyCode::Down => {
                            active = (active + 1) % labels.len();
                        }
                        KeyCode::BackTab | KeyCode::Up => {
                            active = if active == 0 {
                                labels.len() - 1
                            } else {
                                active - 1
                            };
                        }
                        KeyCode::Backspace => {
                            values[active].pop();
                        }
                        KeyCode::Char(c) => {
                            values[active].push(c);
                        }
                        KeyCode::Enter => {
                            clear_block(drawn)?;
                            return Ok(Some(values));
                        }
                        KeyCode::Esc => {
                            clear_block(drawn)?;
                            return Ok(None);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Yes/no question. Enter picks the default. Default is No.
    pub fn confirm(&self, prompt: &str, default_yes: bool) -> Result<bool> {
        let _guard = RawGuard::enter()?;
        let hint = if default_yes { "(Y/n)" } else { "(y/N)" };
        print!("{} {} {} ", self.cyan("◆"), prompt, self.gray(hint));
        flush();
        loop {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if is_ctrl_c(&k) {
                        newline();
                        return Err(Error::Message("Cancelled".to_string()));
                    }
                    match k.code {
                        KeyCode::Char('y') | KeyCode::Char('Y') => {
                            newline();
                            return Ok(true);
                        }
                        KeyCode::Char('n') | KeyCode::Char('N') => {
                            newline();
                            return Ok(false);
                        }
                        KeyCode::Enter => {
                            newline();
                            return Ok(default_yes);
                        }
                        KeyCode::Esc => {
                            newline();
                            return Ok(false);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Two-line sync progress block, updated in place:
    /// ```text
    /// [repo] - [commit]
    ///  50/100   ██████████▒▒▒▒▒▒▒▒▒▒
    /// ```
    /// Only in color TTY mode. `redraw` must be false on the first frame.
    pub fn sync_progress_frame(
        &self,
        repo: &str,
        commit: &str,
        done: u64,
        total: u64,
        redraw: bool,
    ) {
        if !self.color || self.quiet || self.json || !io::stdout().is_terminal() {
            return;
        }
        let cells = 20usize;
        let filled = if total == 0 {
            cells
        } else {
            (((done.min(total) as f64) / (total as f64)) * cells as f64).round() as usize
        }
        .min(cells);
        let line1 = format!("[{}] - [{}]", repo, commit);
        let counter = if total == 0 {
            "100/100".to_string()
        } else {
            format!("{}/{}", done.min(total), total)
        };
        let bar = format!(
            "{}{}",
            self.cyan(&"█".repeat(filled)),
            self.gray(&"▒".repeat(cells - filled))
        );
        let line2 = format!(" {}   {}", pad(&counter, 7), bar);
        let mut out = io::stdout();
        if redraw {
            let _ = execute!(out, MoveUp(2), Clear(ClearType::FromCursorDown));
        }
        let _ = write!(out, "{}\r\n{}\r\n", line1, line2);
        let _ = out.flush();
    }

    /// Arrow-key list. Returns the index of the selected item, or None on Esc.
    pub fn select(&self, prompt: &str, items: &[String], default_idx: usize) -> Result<Option<usize>> {
        if items.is_empty() {
            return Ok(None);
        }
        let _guard = RawGuard::enter()?;
        let mut idx = default_idx.min(items.len() - 1);
        let mut offset = 0usize;
        let mut drawn = 0usize;

        loop {
            clamp_window(&mut idx, &mut offset, items.len(), VISIBLE_SELECT);
            let mut lines: Vec<String> = Vec::new();
            lines.push(format!("{} {}", self.cyan("◆"), prompt));
            for (i, item) in items
                .iter()
                .enumerate()
                .skip(offset)
                .take(VISIBLE_SELECT)
            {
                if i == idx {
                    lines.push(format!("  {} {}", self.cyan("›"), self.cyan_bold(item)));
                } else {
                    lines.push(format!("    {}", item));
                }
            }
            lines.push(format!(
                "  {}",
                self.gray("Up/Down move  Enter select  Esc cancel")
            ));
            redraw(&mut drawn, &lines)?;

            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if is_ctrl_c(&k) {
                        clear_block(drawn)?;
                        return Ok(None);
                    }
                    match k.code {
                        KeyCode::Up => {
                            idx = if idx == 0 { items.len() - 1 } else { idx - 1 };
                        }
                        KeyCode::Down => {
                            idx = (idx + 1) % items.len();
                        }
                        KeyCode::Enter => {
                            clear_block(drawn)?;
                            return Ok(Some(idx));
                        }
                        KeyCode::Esc => {
                            clear_block(drawn)?;
                            return Ok(None);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Interactive folder picker.
    ///
    /// - Starts at `start` (C:\).
    /// - First entry is always `[NEW FOLDER] <new_folder>` (default `C:\gitSnapshots\`).
    /// - Up/Down move, Enter selects, Right opens a folder, Backspace goes up (exits at root), Esc cancels.
    pub fn folder_picker(&self, start: &Path, new_folder: &Path) -> Result<Option<PathBuf>> {
        let _guard = RawGuard::enter()?;
        let mut current = start.to_path_buf();
        let mut idx = 0usize;
        let mut offset = 0usize;
        let mut drawn = 0usize;
        let new_label = format!("[NEW FOLDER] {}", new_folder.display());

        loop {
            let dirs = list_dirs(&current);
            let total = dirs.len() + 1;
            clamp_window(&mut idx, &mut offset, total, VISIBLE_FOLDERS);

            let mut lines: Vec<String> = Vec::new();
            lines.push(format!("{} {}", self.cyan("◆"), "Choose the snapshot folder"));
            lines.push(format!(
                "  {} {}",
                self.gray("Current:"),
                self.cyan_bold(&current.display().to_string())
            ));
            lines.push(String::new());

            let window_end = (offset + VISIBLE_FOLDERS).min(total);
            for slot in offset..window_end {
                let text = if slot == 0 {
                    new_label.clone()
                } else {
                    dirs[slot - 1]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| dirs[slot - 1].display().to_string())
                };
                if slot == idx {
                    lines.push(format!("  {} {}", self.cyan("›"), self.cyan_bold(&text)));
                } else {
                    lines.push(format!("    {}", text));
                }
            }
            lines.push(String::new());
            lines.push(format!(
                "  {}",
                self.gray("Up/Down move  Enter select  Right open  Backspace up  Esc cancel")
            ));
            redraw(&mut drawn, &lines)?;

            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if is_ctrl_c(&k) {
                        clear_block(drawn)?;
                        return Ok(None);
                    }
                    match k.code {
                        KeyCode::Up => {
                            idx = if idx == 0 { total - 1 } else { idx - 1 };
                        }
                        KeyCode::Down => {
                            idx = (idx + 1) % total;
                        }
                        KeyCode::Enter => {
                            clear_block(drawn)?;
                            if idx == 0 {
                                return Ok(Some(new_folder.to_path_buf()));
                            }
                            return Ok(Some(dirs[idx - 1].clone()));
                        }
                        KeyCode::Right => {
                            if idx > 0 {
                                current = dirs[idx - 1].clone();
                                idx = 0;
                                offset = 0;
                            }
                        }
                        KeyCode::Backspace => {
                            match current.parent() {
                                Some(parent) if parent != current.as_path() => {
                                    current = parent.to_path_buf();
                                    idx = 0;
                                    offset = 0;
                                }
                                _ => {
                                    clear_block(drawn)?;
                                    return Ok(None);
                                }
                            }
                        }
                        KeyCode::Esc => {
                            clear_block(drawn)?;
                            return Ok(None);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

/// Visible characters in `text`, ignoring ANSI color escape sequences.
fn visible_len(text: &str) -> usize {
    let mut len = 0usize;
    let mut escape = false;
    for c in text.chars() {
        if escape {
            if c == 'm' {
                escape = false;
            }
        } else if c == '\u{1b}' {
            escape = true;
        } else {
            len += 1;
        }
    }
    len
}

fn pad(text: &str, width: usize) -> String {
    let len = visible_len(text);
    if len >= width {
        text.to_string()
    } else {
        format!("{}{}", text, " ".repeat(width - len))
    }
}

fn is_ctrl_c(k: &KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char('c') | KeyCode::Char('C'))
}

fn flush() {
    let _ = io::stdout().flush();
}

fn newline() {
    print!("\r\n");
    flush();
}

fn clamp_window(idx: &mut usize, offset: &mut usize, total: usize, visible: usize) {
    if total == 0 {
        *idx = 0;
        *offset = 0;
        return;
    }
    if *idx >= total {
        *idx = total - 1;
    }
    if *idx < *offset {
        *offset = *idx;
    }
    if *idx >= *offset + visible {
        *offset = *idx + 1 - visible;
    }
}

fn redraw(drawn: &mut usize, lines: &[String]) -> io::Result<()> {
    let mut out = io::stdout();
    if *drawn > 0 {
        execute!(out, MoveUp(*drawn as u16), Clear(ClearType::FromCursorDown))?;
    }
    for l in lines {
        write!(out, "{}\r\n", l)?;
    }
    out.flush()?;
    *drawn = lines.len();
    Ok(())
}

fn clear_block(drawn: usize) -> io::Result<()> {
    let mut out = io::stdout();
    if drawn > 0 {
        execute!(out, MoveUp(drawn as u16), Clear(ClearType::FromCursorDown))?;
    }
    out.flush()
}

fn list_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect(),
        Err(_) => Vec::new(),
    };
    dirs.sort_by_key(|p| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    dirs
}

/// Raw terminal mode + hidden cursor; restored on drop, also on errors and Ctrl+C.
struct RawGuard;

impl RawGuard {
    fn enter() -> io::Result<RawGuard> {
        terminal::enable_raw_mode()?;
        let _ = execute!(io::stdout(), Hide);
        Ok(RawGuard)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show);
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keeps_selection_visible() {
        let (mut idx, mut offset) = (0usize, 0usize);
        clamp_window(&mut idx, &mut offset, 30, 10);
        assert_eq!((idx, offset), (0, 0));
        idx = 15;
        clamp_window(&mut idx, &mut offset, 30, 10);
        assert_eq!(offset, 6);
        idx = 3;
        clamp_window(&mut idx, &mut offset, 30, 10);
        assert_eq!(offset, 3);
        idx = 99;
        clamp_window(&mut idx, &mut offset, 30, 10);
        assert_eq!(idx, 29);
    }

    #[test]
    fn lists_dirs_sorted_case_insensitive() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "gsync-ui-test-{}-{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(base.join("beta")).unwrap();
        std::fs::create_dir_all(base.join("Alpha")).unwrap();
        std::fs::write(base.join("file.txt"), "x").unwrap();
        let dirs = list_dirs(&base);
        let names: Vec<String> = dirs
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["Alpha".to_string(), "beta".to_string()]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pads_to_column_width() {
        assert_eq!(pad("ab", 4), "ab  ");
        assert_eq!(pad("abcd", 4), "abcd");
        assert_eq!(pad("abcdef", 4), "abcdef");
    }

    #[test]
    fn visible_len_ignores_ansi_colors() {
        let ui = Ui { color: true, quiet: false, json: false };
        let colored = ui.cyan("hello");
        assert!(colored.contains('\u{1b}'));
        assert_eq!(visible_len(&colored), 5);
        assert_eq!(pad(&colored, 7).chars().filter(|c| *c == ' ').count(), 2);
        assert_eq!(visible_len(&pad(&colored, 7)), 7);
    }

    #[test]
    fn quiet_and_json_disable_color() {
        let ui = Ui { color: true, quiet: false, json: false };
        assert!(ui.cyan("x").contains('\u{1b}'));
        let plain = Ui { color: false, quiet: true, json: false };
        assert_eq!(plain.cyan("x"), "x");
    }
}
