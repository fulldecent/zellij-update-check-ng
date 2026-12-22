//! The version table.

use crate::attest::Tone;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ink {
    pub fg: String,
    pub bg: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub title: Ink,
    pub cell: Ink,
    pub selected: Ink,
    pub good: String,
    pub ready: String,
    pub bad: String,
    pub bar: Ink,
    pub key: Ink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintRow {
    pub name: String,
    pub current: String,
    pub latest: String,
    pub status: String,
    pub tone: Tone,
    pub marked: bool,
}

pub struct Scene<'a> {
    pub rows: &'a [PaintRow],
    pub scroll: usize,
    pub selected: usize,
    pub notice: Option<&'a str>,
    pub message: Option<&'a str>,
    pub theme: &'a Theme,
}

pub struct Painted {
    pub lines: Vec<String>,
    pub scroll: usize,
    pub body_rows: usize,
}

pub fn paint(scene: &Scene<'_>, rows: usize, cols: usize) -> Painted {
    if rows == 0 || cols == 0 {
        return Painted {
            lines: Vec::new(),
            scroll: 0,
            body_rows: 0,
        };
    }
    let mut lines = Vec::with_capacity(rows);
    let footer_at = rows - 1;
    let mut used = 0usize;
    if scene.message.is_none() && !scene.rows.is_empty() && used < footer_at {
        lines.push(paint_text(
            &table_line("    Plugin", "Current", "Latest", "Status", cols),
            &scene.theme.title,
        ));
        used += 1;
    }
    if let Some(notice) = scene.notice {
        if used < footer_at {
            lines.push(paint_fg(
                &fit(notice, cols),
                &scene.theme.ready,
                &scene.theme.cell,
            ));
            used += 1;
        }
    }
    let body_rows = footer_at.saturating_sub(used);
    let scroll = clamp_scroll(scene.scroll, scene.rows.len(), body_rows);
    if let Some(message) = scene.message {
        if used < footer_at {
            lines.push(paint_text(&fit(message, cols), &scene.theme.cell));
            used += 1;
        }
    } else {
        for (offset, row) in scene.rows.iter().skip(scroll).take(body_rows).enumerate() {
            let cursor = scroll + offset == scene.selected;
            let base = if cursor {
                &scene.theme.selected
            } else {
                &scene.theme.cell
            };
            lines.push(paint_row(row, base, scene.theme, cols));
            used += 1;
        }
    }
    while used < footer_at {
        lines.push(paint_text(&" ".repeat(cols), &scene.theme.cell));
        used += 1;
    }
    lines.push(paint_keys(cols, scene.theme));
    Painted {
        lines,
        scroll,
        body_rows,
    }
}

fn paint_row(row: &PaintRow, base: &Ink, theme: &Theme, cols: usize) -> String {
    let mark = if row.marked { "[x] " } else { "[ ] " };
    let name = format!("{mark}{}", row.name);
    let status_fg = match row.tone {
        Tone::Good => theme.good.as_str(),
        Tone::Ready => theme.ready.as_str(),
        Tone::Bad => theme.bad.as_str(),
        Tone::Plain => base.fg.as_str(),
    };
    let (name_width, version_width, status_width) = widths(cols);
    if name_width == 0 {
        return paint_text(
            &fit(
                &format!("{name}  {}  {}  {}", row.current, row.latest, row.status),
                cols,
            ),
            base,
        );
    }
    let text = format!(
        "{} {} {} {}",
        fit(&name, name_width),
        fit(&row.current, version_width),
        fit(&row.latest, version_width),
        fit(&row.status, status_width),
    );
    let text = fit(&text, cols);
    let mut chars = text.chars();
    let lead: String = chars
        .by_ref()
        .take(cols.saturating_sub(status_width))
        .collect();
    let status: String = chars.collect();
    format!(
        "\u{1b}[{};{}m{lead}\u{1b}[{status_fg}m{status}\u{1b}[0m",
        base.fg, base.bg
    )
}

fn paint_fg(text: &str, fg: &str, base: &Ink) -> String {
    format!("\u{1b}[{fg};{}m{text}\u{1b}[0m", base.bg)
}

fn table_line(name: &str, current: &str, latest: &str, status: &str, cols: usize) -> String {
    let (name_width, version_width, status_width) = widths(cols);
    if name_width == 0 {
        return fit(&format!("{name}  {current}  {latest}  {status}"), cols);
    }
    let mut line = String::new();
    line.push_str(&fit(name, name_width));
    line.push(' ');
    line.push_str(&fit(current, version_width));
    line.push(' ');
    line.push_str(&fit(latest, version_width));
    line.push(' ');
    line.push_str(&fit(status, status_width));
    fit(&line, cols)
}

fn widths(cols: usize) -> (usize, usize, usize) {
    let gaps = 3;
    if cols <= gaps + 8 {
        return (0, 0, 0);
    }
    let status_width = 18.min(cols / 3).max(8);
    let version_width = 8.min((cols - gaps - status_width) / 3).max(4);
    let name_width = cols.saturating_sub(gaps + status_width + version_width + version_width);
    if name_width < 8 {
        return (0, 0, 0);
    }
    (name_width, version_width, status_width)
}

pub fn clamp_scroll(scroll: usize, len: usize, window: usize) -> usize {
    scroll.min(len.saturating_sub(window))
}

fn fit(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count < width {
        let mut out = text.to_owned();
        out.extend(std::iter::repeat_n(' ', width - count));
        return out;
    }
    if count == width {
        return text.to_owned();
    }
    if width <= 3 {
        return text.chars().take(width).collect();
    }
    let mut out: String = text.chars().take(width - 3).collect();
    out.push_str("...");
    out
}

fn paint_text(text: &str, ink: &Ink) -> String {
    format!("\u{1b}[{};{}m{text}\u{1b}[0m", ink.fg, ink.bg)
}

fn paint_keys(cols: usize, theme: &Theme) -> String {
    let buttons = [
        ("SPACE", "Select"),
        ("A", "All"),
        ("U", "Update"),
        ("R", "Refresh"),
        ("ESC", "Close"),
    ];
    let mut full = Vec::new();
    let mut short = Vec::new();
    let mut keys = Vec::new();
    for (key, label) in buttons {
        full.push(labeled(key, label));
        short.push(if label.len() > 4 {
            labeled(key, "")
        } else {
            labeled(key, label)
        });
        keys.push(labeled(key, ""));
    }
    let chosen = if row_width(&full) <= cols {
        full
    } else if row_width(&short) <= cols {
        short
    } else {
        keys
    };
    let mut out = String::new();
    let mut used = 0usize;
    for piece in chosen {
        let width = piece.chars().count();
        if used + width > cols {
            break;
        }
        out.push_str(&paint_button(&piece, theme));
        used += width;
    }
    if used < cols {
        out.push_str(&paint_text(&" ".repeat(cols - used), &theme.bar));
    }
    out
}

fn labeled(key: &str, label: &str) -> String {
    if label.is_empty() {
        format!(" {key} ")
    } else {
        format!(" {key} {label} ")
    }
}

fn row_width(pieces: &[String]) -> usize {
    pieces.iter().map(|piece| piece.chars().count()).sum()
}

fn paint_button(piece: &str, theme: &Theme) -> String {
    let mut chars = piece.chars();
    let lead = chars.next().unwrap_or(' ');
    let rest: String = chars.collect();
    let key_len = rest.find(' ').unwrap_or(rest.len());
    let key: String = rest.chars().take(key_len).collect();
    let tail: String = rest.chars().skip(key_len).collect();
    format!(
        "{}{}{}",
        paint_text(&lead.to_string(), &theme.bar),
        paint_text(&key, &theme.key),
        paint_text(&tail, &theme.bar)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Theme {
        let ink = |fg: &str, bg: &str| Ink {
            fg: fg.to_owned(),
            bg: bg.to_owned(),
        };
        Theme {
            title: ink("38;5;0", "48;5;7"),
            cell: ink("38;5;15", "48;5;0"),
            selected: ink("38;5;0", "48;5;6"),
            good: "38;5;2".to_owned(),
            ready: "38;5;3".to_owned(),
            bad: "38;5;1".to_owned(),
            bar: ink("38;5;0", "48;5;7"),
            key: ink("38;5;0", "48;5;7"),
        }
    }

    fn row(name: &str, status: &str, tone: Tone) -> PaintRow {
        PaintRow {
            name: name.to_owned(),
            current: "1.0.0".to_owned(),
            latest: "1.2.0".to_owned(),
            status: status.to_owned(),
            tone,
            marked: false,
        }
    }

    #[test]
    fn a_row_shows_the_name_and_the_status() {
        let theme = theme();
        let rows = vec![row("zellij-about-ng", "up to date", Tone::Good)];
        let painted = paint(
            &Scene {
                rows: &rows,
                scroll: 0,
                selected: 0,
                notice: None,
                message: None,
                theme: &theme,
            },
            6,
            72,
        );
        let visible = painted.lines.join("\n");
        assert!(visible.contains("[ ] zellij-about-ng"));
        assert!(visible.contains("up to date"));
        assert!(visible.contains("38;5;2m"));
        assert!(visible.contains("38;5;15"));
        assert!(!visible.contains("38;5;1m"));
        assert!(visible.contains("SPACE"));
        assert!(visible.contains("Select"));
        assert!(visible.contains("ESC"));
        assert!(visible.contains("Close"));
        assert!(visible.contains("Plugin"));
    }

    #[test]
    fn a_plain_row_does_not_use_the_error_color() {
        let theme = theme();
        let rows = vec![row("about", "no latest link", Tone::Plain)];
        let painted = paint(
            &Scene {
                rows: &rows,
                scroll: 0,
                selected: 0,
                notice: None,
                message: None,
                theme: &theme,
            },
            5,
            72,
        );
        let visible = painted.lines.join("\n");
        assert!(visible.contains("no latest link"));
        assert!(!visible.contains("38;5;1m"));
    }

    #[test]
    fn a_mark_shows_a_checked_box() {
        let theme = theme();
        let mut plugin = row("about", "update available", Tone::Ready);
        plugin.marked = true;
        let rows = vec![plugin];
        let painted = paint(
            &Scene {
                rows: &rows,
                scroll: 0,
                selected: 0,
                notice: None,
                message: None,
                theme: &theme,
            },
            5,
            72,
        );
        let visible = painted.lines.join("\n");
        assert!(visible.contains("[x] about"));
        assert!(visible.contains("38;5;3"));
    }

    #[test]
    fn waiting_shows_the_message_without_a_header() {
        let theme = theme();
        let painted = paint(
            &Scene {
                rows: &[],
                scroll: 0,
                selected: 0,
                notice: None,
                message: Some("Waiting for Run commands and Make web requests."),
                theme: &theme,
            },
            4,
            60,
        );
        let visible = painted.lines.join("\n");
        assert!(visible.contains("Waiting for Run commands"));
        assert!(!visible.contains("Plugin"));
    }

    #[test]
    fn scroll_hides_the_first_row() {
        let theme = theme();
        let rows = vec![
            row("first", "up to date", Tone::Good),
            row("second", "update available", Tone::Bad),
        ];
        let painted = paint(
            &Scene {
                rows: &rows,
                scroll: 1,
                selected: 1,
                notice: None,
                message: None,
                theme: &theme,
            },
            3,
            64,
        );
        let visible = painted.lines.join("\n");
        assert!(!visible.contains("first"));
        assert!(visible.contains("[ ] second"));
        assert_eq!(painted.scroll, 1);
    }
}
