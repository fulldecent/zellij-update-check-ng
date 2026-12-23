//! Window that lists installed Zellij plugins and whether each one is current.
//!
//! It fetches when the pane opens. A session-start checker would need a cache.

use std::collections::BTreeMap;
use std::io::{self, Write};

use zellij_tile::prelude::*;

use plugin::attest::{judge, read_attestation, Status, Tone};
use plugin::catalog::{
    display_name, install_request, latest_feed, parse_listing, Catalog, InstallRequest, Listed,
    INSTALL_PLUGIN, LIST_PLUGINS,
};
use plugin::paint::{paint, Click, Hit, Ink, PaintRow, Painted, Scene, Theme};

struct Row {
    file_name: String,
    name: String,
    current: String,
    latest: String,
    status: Status,
    local_version: Option<String>,
    local_hash: Option<String>,
    fetch_url: Option<String>,
    latest_hash: Option<String>,
    latest_sidecar: Option<String>,
    updating: bool,
    marked: bool,
}

struct State {
    permission: Option<PermissionStatus>,
    generation: u64,
    listing: bool,
    rows: Vec<Row>,
    notice: Option<String>,
    cursor: usize,
    scroll: usize,
    queue: Vec<String>,
    installed_count: usize,
    failed_count: usize,
    last_error: Option<String>,
    body_rows: usize,
    plugin_id: Option<u32>,
    titled: bool,
    theme: Theme,
    pointer: Option<(usize, usize)>,
    hits: Vec<Hit>,
    rendered_rows: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            permission: None,
            generation: 0,
            listing: false,
            rows: Vec::new(),
            notice: None,
            cursor: 0,
            scroll: 0,
            queue: Vec::new(),
            installed_count: 0,
            failed_count: 0,
            last_error: None,
            body_rows: 1,
            plugin_id: None,
            titled: false,
            theme: theme_from(&Styling::default()),
            pointer: None,
            hits: Vec::new(),
            rendered_rows: 0,
        }
    }
}

register_plugin!(State);

impl ZellijPlugin for State {
    fn load(&mut self, _configuration: BTreeMap<String, String>) {
        // Run commands reads the plugins folder and installs an update.
        // Make web requests fetches each latest attestation.
        request_permission(&[PermissionType::RunCommands, PermissionType::WebAccess]);
        self.plugin_id = Some(get_plugin_ids().plugin_id);
        subscribe(&[
            EventType::ModeUpdate,
            EventType::PermissionRequestResult,
            EventType::RunCommandResult,
            EventType::WebRequestResult,
            EventType::Key,
            EventType::Mouse,
        ]);
        set_selectable(true);
    }

    fn update(&mut self, event: Event) -> bool {
        match event {
            Event::PermissionRequestResult(status) => self.on_permission(status),
            Event::ModeUpdate(mode_info) => {
                self.theme = theme_from(&mode_info.style.colors);
                true
            }
            Event::RunCommandResult(exit_code, stdout, stderr, context) => {
                self.on_command(exit_code, &stdout, &stderr, &context)
            }
            Event::WebRequestResult(status, _headers, body, context) => {
                self.on_latest(status, &body, &context)
            }
            Event::Key(key) => self.on_key(&key),
            Event::Mouse(mouse) => self.on_mouse(mouse),
            _ => false,
        }
    }

    fn render(&mut self, rows: usize, cols: usize) {
        if rows == 0 || cols == 0 {
            return;
        }
        self.retitle();
        let painted = self.painted(rows, cols);
        self.scroll = painted.scroll;
        self.body_rows = painted.body_rows;
        self.hits = painted.hits;
        self.rendered_rows = rows;
        // A full-width line wraps onto the next row unless autowrap is off.
        print!("\u{1b}[?7l");
        for (index, line) in painted.lines.iter().enumerate() {
            print!("\u{1b}[{};1H{line}", index + 1);
        }
        print!("\u{1b}[0m\u{1b}[?7h");
        let _ = io::stdout().flush();
    }
}

impl State {
    fn on_permission(&mut self, status: PermissionStatus) -> bool {
        let granted = status == PermissionStatus::Granted;
        let changed = self.permission != Some(status);
        self.permission = Some(status);
        if granted && self.rows.is_empty() && !self.listing && self.notice.is_none() {
            self.start_list();
        }
        changed || granted
    }

    fn on_key(&mut self, key: &KeyWithModifier) -> bool {
        if key.bare_key == BareKey::Esc && key.key_modifiers.is_empty() {
            close_self();
            return true;
        }
        if is_refresh(key) {
            self.refresh();
            return true;
        }
        if is_update(key) {
            self.start_update();
            return true;
        }
        if plain_letter(key, 'a') {
            self.select_all();
            return true;
        }
        if !key.key_modifiers.is_empty() {
            return false;
        }
        let page = self.body_rows.max(1);
        match key.bare_key {
            BareKey::Up => self.move_cursor(self.cursor.saturating_sub(1)),
            BareKey::Down => self.move_cursor(self.cursor.saturating_add(1)),
            BareKey::PageUp => self.move_cursor(self.cursor.saturating_sub(page)),
            BareKey::PageDown => self.move_cursor(self.cursor.saturating_add(page)),
            BareKey::Home => self.move_cursor(0),
            BareKey::End => self.move_cursor(usize::MAX),
            BareKey::Char(' ') => self.toggle_mark(),
            _ => return false,
        }
        true
    }

    fn on_mouse(&mut self, mouse: Mouse) -> bool {
        match mouse {
            Mouse::ScrollUp(lines) => {
                self.scroll = self.scroll.saturating_sub(lines);
                true
            }
            Mouse::ScrollDown(lines) => {
                let max = self.rows.len().saturating_sub(self.body_rows);
                self.scroll = self.scroll.saturating_add(lines).min(max);
                true
            }
            Mouse::Hover(line, column) => {
                let next = if line < 0 {
                    None
                } else {
                    Some((line as usize, column))
                };
                let changed = self.pointer != next;
                self.pointer = next;
                changed
            }
            Mouse::LeftClick(line, column) if line >= 0 => {
                let line = line as usize;
                self.pointer = Some((line, column));
                if let Some(click) = self.hit_at(line, column) {
                    return self.on_click(click);
                }
                true
            }
            _ => false,
        }
    }

    fn hit_at(&self, line: usize, column: usize) -> Option<Click> {
        if self.rendered_rows == 0 || line + 1 != self.rendered_rows {
            return None;
        }
        self.hits.iter().find_map(|hit| {
            if column >= hit.x0 && column < hit.x1 {
                Some(hit.click)
            } else {
                None
            }
        })
    }

    fn on_click(&mut self, click: Click) -> bool {
        match click {
            Click::Select => {
                self.toggle_mark();
                true
            }
            Click::All => {
                self.select_all();
                true
            }
            Click::Update => {
                self.start_update();
                true
            }
            Click::Refresh => {
                self.refresh();
                true
            }
            Click::Close => {
                close_self();
                true
            }
        }
    }

    fn toggle_mark(&mut self) {
        if let Some(row) = self.rows.get_mut(self.cursor) {
            row.marked = !row.marked;
        }
    }

    fn select_all(&mut self) {
        let updatable: Vec<bool> = self
            .rows
            .iter()
            .map(|row| row.status.can_update() && !row.updating)
            .collect();
        if !updatable.iter().any(|ready| *ready) {
            self.notice = Some("Nothing to update.".to_owned());
            return;
        }
        let all_marked = self
            .rows
            .iter()
            .zip(&updatable)
            .all(|(row, ready)| !ready || row.marked);
        if all_marked {
            for row in &mut self.rows {
                row.marked = false;
            }
            self.notice = Some("Cleared the selection.".to_owned());
            return;
        }
        for (row, ready) in self.rows.iter_mut().zip(updatable) {
            if ready {
                row.marked = true;
            }
        }
        self.notice = None;
    }

    fn move_cursor(&mut self, next: usize) {
        if self.rows.is_empty() {
            self.cursor = 0;
            return;
        }
        self.cursor = next.min(self.rows.len() - 1);
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.body_rows > 0 && self.cursor >= self.scroll + self.body_rows {
            self.scroll = self.cursor + 1 - self.body_rows;
        }
    }

    fn refresh(&mut self) {
        if self.permission != Some(PermissionStatus::Granted) {
            request_permission(&[PermissionType::RunCommands, PermissionType::WebAccess]);
            self.permission = None;
            self.notice = None;
            return;
        }
        self.start_list();
    }

    fn start_list(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.listing = true;
        self.rows.clear();
        self.notice = None;
        self.cursor = 0;
        self.scroll = 0;
        self.queue.clear();
        self.installed_count = 0;
        self.failed_count = 0;
        self.last_error = None;
        let mut context = BTreeMap::new();
        context.insert("job".to_owned(), "list".to_owned());
        context.insert("generation".to_owned(), self.generation.to_string());
        run_command(&["/bin/sh", "-c", LIST_PLUGINS], context);
    }

    fn on_command(
        &mut self,
        exit_code: Option<i32>,
        stdout: &[u8],
        stderr: &[u8],
        context: &BTreeMap<String, String>,
    ) -> bool {
        match context.get("job").map(String::as_str) {
            Some("list") => self.on_list(exit_code, stdout, stderr, context),
            Some("install") => self.on_install(exit_code, stdout, stderr, context),
            _ => false,
        }
    }

    fn on_list(
        &mut self,
        exit_code: Option<i32>,
        stdout: &[u8],
        stderr: &[u8],
        context: &BTreeMap<String, String>,
    ) -> bool {
        if context.get("job").map(String::as_str) != Some("list") {
            return false;
        }
        if generation_of(context) != Some(self.generation) {
            return false;
        }
        self.listing = false;
        if exit_code != Some(0) {
            self.rows.clear();
            self.notice = Some(notice_or(stderr, "Could not read the plugins folder."));
            return true;
        }
        let Ok(text) = std::str::from_utf8(stdout) else {
            self.notice = Some("Could not read the plugins folder.".to_owned());
            return true;
        };
        match parse_listing(text) {
            Err(error) => {
                self.notice = Some(error);
                true
            }
            Ok(Catalog::MissingFolder) => {
                self.notice = Some("There is no plugins folder.".to_owned());
                true
            }
            Ok(Catalog::Empty) => {
                self.notice = Some("The plugins folder has no wasm files.".to_owned());
                true
            }
            Ok(Catalog::Plugins(listed)) => {
                self.rows = listed.into_iter().map(row_from).collect();
                self.rows.sort_by(|left, right| {
                    left.name
                        .cmp(&right.name)
                        .then(left.file_name.cmp(&right.file_name))
                });
                self.fetch_latest();
                true
            }
        }
    }

    fn fetch_latest(&self) {
        let generation = self.generation.to_string();
        let jobs: Vec<(String, String)> = self
            .rows
            .iter()
            .filter_map(|row| {
                row.fetch_url
                    .clone()
                    .map(|url| (row.file_name.clone(), url))
            })
            .collect();
        for (file_name, url) in jobs {
            let mut headers = BTreeMap::new();
            headers.insert("User-Agent".to_owned(), "zellij-update-check-ng".to_owned());
            let mut context = BTreeMap::new();
            context.insert("plugin".to_owned(), file_name);
            context.insert("generation".to_owned(), generation.clone());
            web_request(url, HttpVerb::Get, headers, Vec::new(), context);
        }
    }

    fn on_latest(&mut self, status: u16, body: &[u8], context: &BTreeMap<String, String>) -> bool {
        if generation_of(context) != Some(self.generation) {
            return false;
        }
        let Some(file_name) = context.get("plugin") else {
            return false;
        };
        let Some(row) = self.rows.iter_mut().find(|row| row.file_name == *file_name) else {
            return false;
        };
        if status != 200 {
            row.latest = "none".to_owned();
            row.status = Status::CouldNotLoad(status);
            return true;
        }
        let Ok(text) = std::str::from_utf8(body) else {
            row.latest = "none".to_owned();
            row.status = Status::Unreadable;
            return true;
        };
        match read_attestation(text, file_name) {
            Ok(attestation) => {
                row.latest = attestation
                    .version
                    .clone()
                    .unwrap_or_else(|| "none".to_owned());
                row.latest_hash = attestation.sha256.clone();
                row.latest_sidecar = Some(text.to_owned());
                row.status = judge(
                    row.local_version.as_deref(),
                    row.local_hash.as_deref(),
                    attestation.version.as_deref(),
                    attestation.sha256.as_deref(),
                );
            }
            Err(_) => {
                row.latest = "none".to_owned();
                row.status = Status::Unreadable;
            }
        }
        true
    }

    fn start_update(&mut self) {
        if self.rows.iter().any(|row| row.updating) || !self.queue.is_empty() {
            self.notice = Some("An update is still running.".to_owned());
            return;
        }
        let marked: Vec<String> = self
            .rows
            .iter()
            .filter(|row| row.marked)
            .map(|row| row.file_name.clone())
            .collect();
        if marked.is_empty() {
            self.notice =
                Some("Select a plugin with space, or press a for every update.".to_owned());
            return;
        }
        self.queue = marked;
        self.installed_count = 0;
        self.failed_count = 0;
        self.last_error = None;
        self.pump_queue();
    }

    fn pump_queue(&mut self) {
        while let Some(file_name) = self.queue.first().cloned() {
            match self.prepare_install(&file_name) {
                Some(request) => {
                    if let Some(row) = self.rows.iter_mut().find(|row| row.file_name == file_name) {
                        row.updating = true;
                    }
                    self.notice = Some(format!("Downloading {file_name}."));
                    let mut context = BTreeMap::new();
                    context.insert("job".to_owned(), "install".to_owned());
                    context.insert("plugin".to_owned(), file_name);
                    context.insert("generation".to_owned(), self.generation.to_string());
                    run_command(
                        &[
                            "/bin/sh",
                            "-c",
                            INSTALL_PLUGIN,
                            "install",
                            &request.wasm_url,
                            &request.sha256,
                            &request.file_name,
                            &request.sidecar_base64,
                        ],
                        context,
                    );
                    return;
                }
                None => {
                    self.queue.remove(0);
                }
            }
        }
        self.finish_queue();
    }

    fn prepare_install(&mut self, file_name: &str) -> Option<InstallRequest> {
        let fields = {
            let row = self.rows.iter().find(|row| row.file_name == file_name)?;
            if !row.status.can_update() {
                return None;
            }
            Some((
                row.fetch_url.clone(),
                row.latest_hash.clone(),
                row.latest_sidecar.clone(),
            ))
        };
        let (manifest, hash, sidecar) = fields?;
        let manifest = manifest?;
        let hash = hash?;
        let sidecar = sidecar?;
        match install_request(&manifest, file_name, &hash, &sidecar) {
            Ok(request) => Some(request),
            Err(notice) => {
                self.failed_count += 1;
                self.last_error = Some(notice.to_owned());
                None
            }
        }
    }

    fn finish_queue(&mut self) {
        self.notice = Some(if self.installed_count == 0 && self.failed_count == 0 {
            "Nothing selected can be updated.".to_owned()
        } else if self.installed_count == 0 {
            self.last_error
                .clone()
                .unwrap_or_else(|| "Could not install the selection.".to_owned())
        } else if self.installed_count == 1 {
            let mut notice = "Installed 1 plugin. Start a new session to load it.".to_owned();
            if self.failed_count > 0 {
                if let Some(error) = &self.last_error {
                    notice = format!("{notice} {error}");
                }
            }
            notice
        } else {
            let mut notice = format!(
                "Installed {} plugins. Start a new session to load them.",
                self.installed_count
            );
            if self.failed_count > 0 {
                if let Some(error) = &self.last_error {
                    notice = format!("{notice} {error}");
                }
            }
            notice
        });
    }

    fn on_install(
        &mut self,
        exit_code: Option<i32>,
        stdout: &[u8],
        stderr: &[u8],
        context: &BTreeMap<String, String>,
    ) -> bool {
        if generation_of(context) != Some(self.generation) {
            return false;
        }
        let Some(file_name) = context.get("plugin") else {
            return false;
        };
        let Some(row) = self.rows.iter_mut().find(|row| row.file_name == *file_name) else {
            return false;
        };
        row.updating = false;
        let installed = exit_code == Some(0)
            && String::from_utf8_lossy(stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                == "INSTALLED";
        let failure = if installed {
            row.current = row.latest.clone();
            if row.latest != "none" {
                row.local_version = Some(row.latest.clone());
            }
            row.local_hash = row.latest_hash.clone();
            row.status = Status::UpToDate;
            row.marked = false;
            None
        } else if exit_code != Some(0) {
            Some(notice_or(stderr, "Could not install this plugin."))
        } else {
            let token = String::from_utf8_lossy(stdout);
            let token = token.lines().next().unwrap_or("").trim();
            Some(
                match token {
                    "MISMATCH" => "The download did not match the attestation.",
                    "NOCURL" => "curl is not installed.",
                    "NOOPENSSL" => "openssl is not installed.",
                    "NOHASH" => "Could not hash the download.",
                    "NODIR" => "There is no plugins folder.",
                    "DOWNLOAD" => "Could not download the wasm.",
                    _ => "Could not install this plugin.",
                }
                .to_owned(),
            )
        };
        if self.queue.first().map(String::as_str) == Some(file_name.as_str()) {
            self.queue.remove(0);
        }
        if installed {
            self.installed_count += 1;
        } else if let Some(failure) = failure {
            self.failed_count += 1;
            self.last_error = Some(failure);
        }
        self.pump_queue();
        true
    }

    fn painted(&self, rows: usize, cols: usize) -> Painted {
        let painted_rows: Vec<PaintRow> = self
            .rows
            .iter()
            .map(|row| {
                let (status, tone) = if row.updating {
                    ("updating".to_owned(), Tone::Ready)
                } else {
                    (row.status.label(), row.status.tone())
                };
                PaintRow {
                    name: row.name.clone(),
                    current: row.current.clone(),
                    latest: row.latest.clone(),
                    status,
                    tone,
                    marked: row.marked,
                }
            })
            .collect();
        paint(
            &Scene {
                rows: &painted_rows,
                scroll: self.scroll,
                selected: self.cursor,
                notice: self.notice.as_deref(),
                message: self.message(),
                theme: &self.theme,
                hover: self.hover_column(rows),
            },
            rows,
            cols,
        )
    }

    fn message(&self) -> Option<&str> {
        if self.permission != Some(PermissionStatus::Granted) {
            return Some(if self.permission == Some(PermissionStatus::Denied) {
                "Allow Run commands and Make web requests."
            } else {
                "Waiting for Run commands and Make web requests."
            });
        }
        if self.listing && self.rows.is_empty() {
            return Some("Reading the plugins folder.");
        }
        None
    }

    fn hover_column(&self, rows: usize) -> Option<usize> {
        let (line, column) = self.pointer?;
        if rows > 0 && line + 1 == rows {
            Some(column)
        } else {
            None
        }
    }

    fn retitle(&mut self) {
        if self.titled {
            return;
        }
        if let Some(plugin_id) = self.plugin_id {
            rename_plugin_pane(plugin_id, "Plugin versions");
            self.titled = true;
        }
    }
}

fn row_from(listed: Listed) -> Row {
    let name = display_name(&listed.file_name);
    let Some(sidecar) = listed.sidecar else {
        return Row {
            file_name: listed.file_name,
            name,
            current: "none".to_owned(),
            latest: "none".to_owned(),
            status: Status::NoAttestation,
            local_version: None,
            local_hash: None,
            fetch_url: None,
            latest_hash: None,
            latest_sidecar: None,
            updating: false,
            marked: false,
        };
    };
    let parsed = read_attestation(&sidecar, &listed.file_name);
    let readable = parsed.is_ok();
    let attestation = parsed.unwrap_or_default();
    let fetch_url = latest_feed(
        attestation.latest_url.as_deref(),
        attestation.repository.as_deref(),
        &listed.file_name,
    );
    let current = attestation
        .version
        .clone()
        .unwrap_or_else(|| "none".to_owned());
    let (status, latest) = if fetch_url.is_some() {
        (Status::Checking, "loading".to_owned())
    } else if !readable {
        (Status::Unreadable, "none".to_owned())
    } else if attestation.version.is_none() {
        (Status::NoVersion, "none".to_owned())
    } else {
        (Status::NoLatestLink, "none".to_owned())
    };
    Row {
        file_name: listed.file_name,
        name,
        current,
        latest,
        status,
        local_version: attestation.version,
        local_hash: attestation.sha256,
        fetch_url,
        latest_hash: None,
        latest_sidecar: None,
        updating: false,
        marked: false,
    }
}

fn generation_of(context: &BTreeMap<String, String>) -> Option<u64> {
    context.get("generation")?.parse().ok()
}

fn notice_or(bytes: &[u8], fallback: &str) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.trim().lines().next().unwrap_or("").trim();
    if line.is_empty() {
        fallback.to_owned()
    } else {
        line.to_owned()
    }
}

fn is_refresh(key: &KeyWithModifier) -> bool {
    plain_letter(key, 'r')
}

fn is_update(key: &KeyWithModifier) -> bool {
    plain_letter(key, 'u')
}

fn plain_letter(key: &KeyWithModifier, letter: char) -> bool {
    let upper = letter.to_ascii_uppercase();
    matches!(key.bare_key, BareKey::Char(found) if found == letter || found == upper)
        && key
            .key_modifiers
            .iter()
            .all(|modifier| *modifier == KeyModifier::Shift)
}

fn theme_from(styling: &Styling) -> Theme {
    Theme {
        title: ink(&styling.table_title),
        cell: ink(&styling.table_cell_unselected),
        selected: ink(&styling.table_cell_selected),
        good: sgr(styling.exit_code_success.base, true),
        ready: sgr(styling.text_unselected.emphasis_0, true),
        bad: sgr(styling.exit_code_error.base, true),
        bar: Ink {
            fg: sgr(styling.ribbon_unselected.background, true),
            bg: sgr(styling.text_unselected.background, false),
        },
        key: Ink {
            fg: sgr(styling.ribbon_unselected.base, true),
            bg: sgr(styling.ribbon_unselected.background, false),
        },
    }
}

fn ink(style: &StyleDeclaration) -> Ink {
    Ink {
        fg: sgr(style.base, true),
        bg: sgr(style.background, false),
    }
}

fn sgr(color: PaletteColor, foreground: bool) -> String {
    let channel = if foreground { 38 } else { 48 };
    match color {
        PaletteColor::Rgb((red, green, blue)) => format!("{channel};2;{red};{green};{blue}"),
        PaletteColor::EightBit(index) => format!("{channel};5;{index}"),
    }
}
